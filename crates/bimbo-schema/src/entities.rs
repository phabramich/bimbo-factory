use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::enums::{
    AssemblyUsage, BrepFormat, BuildingKind, ClassificationSystem, ComponentCategory, CoveringKind,
    Discipline, EntityType, FlowDirection, FootingKind, GroupKind, HostingMode, JoinPolicy,
    LayerRole, MassOperation, MassUsage, MaterialCategory, MemberRole, MepDomain, MepNodeKind,
    MepSegmentKind, MeshFormat, OpeningKind, OpeningOperation, PhaseKind, ProfileUsage,
    SectionJustify, SiteElementKind, SlabKind, SpaceFunction, StairConstruction, StoreyKind,
    WallAlignment, WallSide, ZoneKind,
};
use crate::geometry::{
    Aabb3, Curve2, Curve3, HeightField, Placement2, Placement3, Point2, Point3, Polygon2, Profile2,
    Region2, VerticalSpan, WorldPlacement,
};

pub type EntityId = String;

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_true(v: &bool) -> bool {
    *v
}

fn default_true() -> bool {
    true
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_default_join_policy(v: &JoinPolicy) -> bool {
    *v == JoinPolicy::Auto
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassificationRef {
    pub system: ClassificationSystem,
    pub code: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExternalRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifc_guid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_system: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhaseSpan {
    pub created_phase_id: EntityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demolished_phase_id: Option<EntityId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntityMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<PhaseSpan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classification: Vec<ClassificationRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_ref: Option<ExternalRef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MaterialLayer {
    pub material_id: EntityId,
    pub thickness: f64,
    pub role: LayerRole,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum GridLayoutRule {
    FixedDistance { spacing: f64 },
    FixedCount { count: u32 },
    MaxSpacing { max: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SlabSlope {
    pub origin: Point2,
    pub direction: Point2,
    pub grade: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoofEdgeOverride {
    pub edge_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope_rad: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhang: Option<f64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_gable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoofFacet {
    pub vertices: Vec<Point3>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SolidPrim {
    Box {
        min: Point3,
        max: Point3,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "materialId"
        )]
        material_id: Option<EntityId>,
    },
    Cylinder {
        base: Point3,
        radius: f64,
        height: f64,
        axis: Point3,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "materialId"
        )]
        material_id: Option<EntityId>,
    },
    Sphere {
        center: Point3,
        radius: f64,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "materialId"
        )]
        material_id: Option<EntityId>,
    },
    Extrude {
        region: Region2,
        #[serde(rename = "zMin")]
        z_min: f64,
        #[serde(rename = "zMax")]
        z_max: f64,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "materialId"
        )]
        material_id: Option<EntityId>,
    },
}

impl SolidPrim {
    pub fn material_id(&self) -> Option<&str> {
        match self {
            Self::Box { material_id, .. }
            | Self::Cylinder { material_id, .. }
            | Self::Sphere { material_id, .. }
            | Self::Extrude { material_id, .. } => material_id.as_deref(),
        }
    }

    pub fn local_aabb(&self) -> Option<Aabb3> {
        match self {
            Self::Box { min, max, .. } => Some(Aabb3 {
                min: *min,
                max: *max,
            }),
            Self::Cylinder {
                base,
                radius,
                height,
                axis,
                ..
            } => {
                let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
                let dir = if len > 0.0 {
                    [axis[0] / len, axis[1] / len, axis[2] / len]
                } else {
                    [0.0, 0.0, 1.0]
                };
                let top = [
                    base[0] + dir[0] * height,
                    base[1] + dir[1] * height,
                    base[2] + dir[2] * height,
                ];
                // The end disks only extend perpendicular to the cylinder axis.
                let r = dir.map(|n| radius * (1.0 - n * n).max(0.0).sqrt());
                Some(Aabb3 {
                    min: std::array::from_fn(|i| base[i].min(top[i]) - r[i]),
                    max: std::array::from_fn(|i| base[i].max(top[i]) + r[i]),
                })
            }
            Self::Sphere { center, radius, .. } => {
                let r = *radius;
                Some(Aabb3 {
                    min: [center[0] - r, center[1] - r, center[2] - r],
                    max: [center[0] + r, center[1] + r, center[2] + r],
                })
            }
            Self::Extrude {
                region,
                z_min,
                z_max,
                ..
            } => {
                let b2 = region.aabb2()?;
                Some(Aabb3 {
                    min: [b2.min[0], b2.min[1], *z_min],
                    max: [b2.max[0], b2.max[1], *z_max],
                })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ShapeAsset {
    Primitives {
        items: Vec<SolidPrim>,
    },
    MeshRef {
        sha256: String,
        format: MeshFormat,
        #[serde(rename = "bboxMin")]
        bbox_min: Point3,
        #[serde(rename = "bboxMax")]
        bbox_max: Point3,
    },
    BrepRef {
        sha256: String,
        format: BrepFormat,
        #[serde(rename = "bboxMin")]
        bbox_min: Point3,
        #[serde(rename = "bboxMax")]
        bbox_max: Point3,
    },
}

impl ShapeAsset {
    pub fn local_aabb(&self) -> Option<Aabb3> {
        match self {
            Self::Primitives { items } => {
                let mut acc: Option<Aabb3> = None;
                for item in items {
                    if let Some(b) = item.local_aabb() {
                        acc = Some(match acc {
                            Some(cur) => cur.union(&b),
                            None => b,
                        });
                    }
                }
                acc
            }
            Self::MeshRef {
                bbox_min, bbox_max, ..
            }
            | Self::BrepRef {
                bbox_min, bbox_max, ..
            } => Some(Aabb3 {
                min: *bbox_min,
                max: *bbox_max,
            }),
        }
    }

    pub fn asset_sha256(&self) -> Option<&str> {
        match self {
            Self::Primitives { .. } => None,
            Self::MeshRef { sha256, .. } | Self::BrepRef { sha256, .. } => Some(sha256.as_str()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectorSpecs {
    Fluid {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "designFlowM3s"
        )]
        design_flow_m3s: Option<f64>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "nominalPressurePa"
        )]
        nominal_pressure_pa: Option<f64>,
    },
    Electrical {
        #[serde(rename = "voltageV")]
        voltage_v: f64,
        phases: u8,
        poles: u8,
        #[serde(rename = "loadVa")]
        load_va: f64,
        #[serde(rename = "powerFactor")]
        power_factor: f64,
    },
    Signal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorDef {
    pub id: String,
    pub position: Point3,
    pub direction: Point3,
    pub domain: MepDomain,
    #[serde(default)]
    pub flow: FlowDirection,
    pub profile: Profile2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rated_specs: Option<ConnectorSpecs>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum HostPlacement {
    Free {
        placement: Placement3,
    },
    WallFace {
        #[serde(rename = "wallId")]
        wall_id: EntityId,
        #[serde(rename = "offsetAlongCurve")]
        offset_along_curve: f64,
        #[serde(rename = "elevationFromBase")]
        elevation_from_base: f64,
        #[serde(default)]
        side: WallSide,
        #[serde(default, skip_serializing_if = "is_zero", rename = "rotationInPlane")]
        rotation_in_plane: f64,
    },
    Surface {
        #[serde(rename = "hostId")]
        host_id: EntityId,
        xy: Point2,
        #[serde(default, skip_serializing_if = "is_zero", rename = "zOffset")]
        z_offset: f64,
        #[serde(default, skip_serializing_if = "is_zero", rename = "rotationZ")]
        rotation_z: f64,
    },
    Inline {
        #[serde(rename = "segmentId")]
        segment_id: EntityId,
        #[serde(rename = "paramT")]
        param_t: f64,
        #[serde(default, skip_serializing_if = "is_zero", rename = "rollRad")]
        roll_rad: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MepSystemSpecs {
    Fluid {
        medium: String,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "designTempC"
        )]
        design_temp_c: Option<f64>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "designPressurePa"
        )]
        design_pressure_pa: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none", rename = "minSlope")]
        min_slope: Option<f64>,
    },
    Electrical {
        #[serde(rename = "voltageV")]
        voltage_v: f64,
        phases: u8,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "breakerAmps"
        )]
        breaker_amps: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        poles: Option<u8>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            rename = "circuitCode"
        )]
        circuit_code: Option<String>,
    },
    Data {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PortRef {
    pub instance_id: EntityId,
    pub connector_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum RoofForm {
    Footprint {
        geometry: Region2,
        #[serde(rename = "defaultSlopeRad")]
        default_slope_rad: f64,
        #[serde(default, rename = "defaultOverhang")]
        default_overhang: f64,
        #[serde(
            default,
            skip_serializing_if = "Vec::is_empty",
            rename = "edgeOverrides"
        )]
        edge_overrides: Vec<RoofEdgeOverride>,
    },
    Facets {
        planes: Vec<RoofFacet>,
    },
    Freeform {
        shape: ShapeAsset,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurtainGridEdgeRef {
    pub u_index: usize,
    pub v_index: usize,
    pub vertical: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CurtainPanelReplacement {
    Assembly {
        #[serde(rename = "assemblyId")]
        assembly_id: EntityId,
    },
    Opening {
        #[serde(rename = "openingTypeId")]
        opening_type_id: EntityId,
    },
    Empty,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurtainPanelOverride {
    pub u_index: usize,
    pub v_index: usize,
    pub replacement: CurtainPanelReplacement,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurtainOverrides {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_u: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_v: Vec<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_mullions: Vec<CurtainGridEdgeRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panel_overrides: Vec<CurtainPanelOverride>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StairPart {
    Flight {
        path: Curve2,
        width: f64,
        #[serde(rename = "riserCount")]
        riser_count: u32,
        #[serde(rename = "startZ")]
        start_z: f64,
        #[serde(rename = "endZ")]
        end_z: f64,
    },
    Landing {
        geometry: Region2,
        #[serde(rename = "elevationZ")]
        elevation_z: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thickness: Option<f64>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RampPart {
    Run {
        path: Curve2,
        width: f64,
        #[serde(rename = "startZ")]
        start_z: f64,
        #[serde(rename = "endZ")]
        end_z: f64,
    },
    Landing {
        geometry: Region2,
        #[serde(rename = "elevationZ")]
        elevation_z: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum RailingSource {
    Path {
        curves: Vec<Curve3>,
    },
    Hosted {
        #[serde(rename = "hostId")]
        host_id: EntityId,
        side: WallSide,
        #[serde(default)]
        offset: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "host", rename_all = "camelCase")]
pub enum OpeningPlacement {
    Wall {
        #[serde(rename = "offsetAlongAxis")]
        offset_along_axis: f64,
        #[serde(rename = "sillHeight")]
        sill_height: f64,
        width: f64,
        height: f64,
    },
    Planar {
        geometry: Region2,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "shape", rename_all = "camelCase")]
pub enum FootingGeometry {
    Point {
        at: Point2,
        #[serde(default, rename = "rotationZ")]
        rotation_z: f64,
        depth: f64,
    },
    Strip {
        curve: Curve2,
        depth: f64,
    },
    Polygon {
        region: Region2,
    },
}

// ---------- Cluster 1: Spatial & Datums ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SiteEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub world: Option<WorldPlacement>,
    pub boundary: Option<Region2>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuildingEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub placement: Placement2,
    #[serde(default)]
    pub kind: BuildingKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SectionEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub placement: Placement2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section_code: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoreyEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub elevation: f64,
    pub height: f64,
    #[serde(default)]
    pub kind: StoreyKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GridAxisEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub curve: Curve2,
}

impl GridAxisEntity {
    pub fn length(&self) -> f64 {
        self.curve.length()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BoundaryWall {
    pub wall_id: EntityId,
    /// Center denotes the reference axis, left/right a physical face.
    pub side: WallSide,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpaceEntity {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundary_walls: Vec<BoundaryWall>,
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub function: SpaceFunction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    pub geometry: Region2,
    pub base_offset: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unheated: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ZoneEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub kind: ZoneKind,
    pub space_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

// ---------- Cluster 2: Catalog / Types ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MaterialEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub category: MaterialCategory,
    pub color: String,
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal_conductivity_wmk: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength_grade: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssemblyTypeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub usage: AssemblyUsage,
    pub layers: Vec<MaterialLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_rating: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acoustic_rw_db: Option<f64>,
}

impl AssemblyTypeEntity {
    pub fn total_thickness(&self) -> f64 {
        self.layers.iter().map(|l| l.thickness).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfileTypeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub usage: ProfileUsage,
    pub profile: Profile2,
    pub material_id: EntityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insulation_material_id: Option<EntityId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpeningTypeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub kind: OpeningKind,
    pub default_width: f64,
    pub default_height: f64,
    pub default_sill: f64,
    #[serde(default)]
    pub operation: OpeningOperation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_material_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_material_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_type_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fire_rating: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u_value_wm2k: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acoustic_rw_db: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurtainWallTypeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub u_grid: GridLayoutRule,
    pub v_grid: GridLayoutRule,
    pub mullion_profile_id: EntityId,
    pub transom_profile_id: EntityId,
    pub panel_assembly_id: EntityId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StairTypeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    #[serde(default)]
    pub construction: StairConstruction,
    pub min_tread: f64,
    pub max_riser: f64,
    pub waist_thickness: f64,
    pub material_id: EntityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_railing_profile_id: Option<EntityId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FamilyTypeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub category: ComponentCategory,
    #[serde(default)]
    pub hosting: HostingMode,
    pub shape: ShapeAsset,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connectors: Vec<ConnectorDef>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_scale_override: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ifc_class_hint: Option<String>,
}

// ---------- Cluster 3: Architecture (AR) ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WallEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub curve: Curve2,
    pub base_offset: f64,
    pub span: VerticalSpan,
    pub alignment: WallAlignment,
    #[serde(default, skip_serializing_if = "is_false")]
    pub structural: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub room_bounding: bool,
    #[serde(default, skip_serializing_if = "is_default_join_policy")]
    pub join_policy: JoinPolicy,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slant_rad: f64,
}

impl WallEntity {
    pub fn length(&self) -> f64 {
        self.curve.length()
    }

    pub fn cross_axis_span(&self, thickness: f64) -> (f64, f64) {
        match self.alignment {
            WallAlignment::Center => (-0.5 * thickness, 0.5 * thickness),
            WallAlignment::Left => (0.0, thickness),
            WallAlignment::Right => (-thickness, 0.0),
        }
    }

    /// Returns a CCW footprint polygon in Storey XY (exact quad for `Line`, sampled strip for `Arc`).
    pub fn footprint_ring(&self, thickness: f64, max_chord_err: f64) -> Vec<Point2> {
        let (y_min, y_max) = self.cross_axis_span(thickness);
        let samples = self.curve.sample_polyline(max_chord_err);
        if samples.len() < 2 {
            return Vec::new();
        }
        let len = self.curve.length();
        let mut right_side = Vec::with_capacity(samples.len());
        let mut left_side = Vec::with_capacity(samples.len());
        let denom = (samples.len() - 1) as f64;
        for (i, &pt) in samples.iter().enumerate() {
            let s = len * (i as f64) / denom;
            let u = self.curve.tangent_at_distance(s);
            let n = [-u[1], u[0]];
            right_side.push([pt[0] + n[0] * y_min, pt[1] + n[1] * y_min]);
            left_side.push([pt[0] + n[0] * y_max, pt[1] + n[1] * y_max]);
        }
        left_side.reverse();
        right_side.extend(left_side);
        right_side
    }

    /// Exact 4-vertex CCW quad for straight walls (falls back to sampled endpoints for arcs).
    pub fn footprint(&self, thickness: f64) -> [Point2; 4] {
        let start = self.curve.start();
        let end = self.curve.end();
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let len = dx.hypot(dy);
        if len == 0.0 {
            return [start, start, start, start];
        }
        let ux = dx / len;
        let uy = dy / len;
        let nx = -uy;
        let ny = ux;
        let (y_min, y_max) = self.cross_axis_span(thickness);
        [
            [start[0] + nx * y_min, start[1] + ny * y_min],
            [end[0] + nx * y_min, end[1] + ny * y_min],
            [end[0] + nx * y_max, end[1] + ny * y_max],
            [start[0] + nx * y_max, start[1] + ny * y_max],
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OpeningEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub kind: OpeningKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_id: Option<EntityId>,
    pub placement: OpeningPlacement,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_facing: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_hand: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SlabEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub kind: SlabKind,
    pub geometry: Region2,
    pub elevation_offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope: Option<SlabSlope>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub structural: bool,
}

impl SlabEntity {
    pub fn top_z_at(&self, p: Point2) -> f64 {
        match self.slope {
            Some(s) => {
                let d =
                    (p[0] - s.origin[0]) * s.direction[0] + (p[1] - s.origin[1]) * s.direction[1];
                self.elevation_offset + d * s.grade
            }
            None => self.elevation_offset,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoofEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub elevation_offset: f64,
    pub form: RoofForm,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CurtainWallEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub curve: Curve2,
    pub base_offset: f64,
    pub span: VerticalSpan,
    #[serde(default)]
    pub overrides: CurtainOverrides,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StairEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub base_offset: f64,
    pub span: VerticalSpan,
    pub parts: Vec<StairPart>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RampEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub base_offset: f64,
    pub parts: Vec<RampPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_allowed_slope: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RailingEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub height: f64,
    pub source: RailingSource,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShaftEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub geometry: Region2,
    pub base_storey_id: EntityId,
    pub base_offset: f64,
    pub top_storey_id: EntityId,
    pub top_offset: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum CoveringSurface {
    Horizontal {
        geometry: Region2,
        #[serde(rename = "elevationOffset")]
        elevation_offset: f64,
        #[serde(default = "default_true", rename = "extrudeUp")]
        extrude_up: bool,
    },
    WallFace {
        #[serde(rename = "wallId")]
        wall_id: EntityId,
        #[serde(default)]
        side: WallSide,
        #[serde(rename = "uStart")]
        u_start: f64,
        #[serde(rename = "uEnd")]
        u_end: f64,
        #[serde(rename = "zStart")]
        z_start: f64,
        #[serde(rename = "zEnd")]
        z_end: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CoveringEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub kind: CoveringKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<EntityId>,
    pub surface: CoveringSurface,
}

// ---------- Cluster 4: Structure (KR) ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ColumnEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub base: Point2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_delta: Option<Point2>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_z: f64,
    pub base_offset: f64,
    pub span: VerticalSpan,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub structural: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub room_bounding: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub role: MemberRole,
    pub curve: Curve3,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub roll_rad: f64,
    #[serde(default)]
    pub justify: SectionJustify,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub start_setback: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub end_setback: f64,
    #[serde(default, skip_serializing_if = "is_default_join_policy")]
    pub join_policy: JoinPolicy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FootingEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub kind: FootingKind,
    pub type_id: EntityId,
    pub elevation_offset: f64,
    pub geometry: FootingGeometry,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinearArray {
    pub direction: Point3,
    pub spacing: f64,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RebarSpec {
    BarSet {
        path: Vec<Curve3>,
        #[serde(rename = "bendRadius")]
        bend_radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        distribution: Option<LinearArray>,
    },
    MeshSheet {
        geometry: Region2,
        #[serde(rename = "elevationZ")]
        elevation_z: f64,
        #[serde(rename = "stepX")]
        step_x: f64,
        #[serde(rename = "stepY")]
        step_y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none", rename = "diameterY")]
        diameter_y: Option<f64>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReinforcementEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub material_id: EntityId,
    pub diameter: f64,
    pub grade: String,
    pub spec: RebarSpec,
}

// ---------- Cluster 5: MEP Engineering Graph ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MepSystemEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub domain: MepDomain,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_instance_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specs: Option<MepSystemSpecs>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MepNodeEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub position: Point3,
    #[serde(default)]
    pub kind: MepNodeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_ref: Option<PortRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fitting_instance_id: Option<EntityId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MepSegmentEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub kind: MepSegmentKind,
    pub type_id: EntityId,
    pub start_node_id: EntityId,
    pub end_node_id: EntityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mid_point: Option<Point3>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub roll_rad: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insulation_thickness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosted_in_carrier_id: Option<EntityId>,
}

// ---------- Cluster 6: Universal Placed Objects ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FamilyInstanceEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub type_id: EntityId,
    pub placement: HostPlacement,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mirrored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_override_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Point3>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    #[serde(default)]
    pub kind: GroupKind,
    pub member_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_key: Option<String>,
}

// ---------- Cluster 7: Site, Terrain & Early Massing ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Excavation {
    pub geometry: Region2,
    pub bottom_elevation: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TerrainEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_id: Option<EntityId>,
    pub surface: HeightField,
    pub base_thickness: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excavations: Vec<Excavation>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "shape", rename_all = "camelCase")]
pub enum SiteGeometry {
    Area { region: Region2 },
    Corridor { path: Vec<Curve2>, width: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SiteElementEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub kind: SiteElementKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_id: Option<EntityId>,
    pub geometry: SiteGeometry,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub elevation_offset: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub drape_on_terrain: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum MassForm {
    Extruded {
        base: Region2,
        #[serde(rename = "baseOffset")]
        base_offset: f64,
        height: f64,
    },
    Lofted {
        base: Polygon2,
        top: Polygon2,
        #[serde(rename = "baseOffset")]
        base_offset: f64,
        height: f64,
    },
    Freeform {
        shape: ShapeAsset,
        placement: Placement3,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MassEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    #[serde(default)]
    pub operation: MassOperation,
    #[serde(default)]
    pub usage: MassUsage,
    pub form: MassForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nominal_depth: Option<f64>,
}

// ---------- Cluster 8: Lifecycle & Federation ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhaseEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub order: u32,
    pub kind: PhaseKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelLinkEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    #[serde(flatten, default)]
    pub meta: EntityMeta,
    pub uri: String,
    #[serde(default)]
    pub discipline: Discipline,
    pub placement: Placement3,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_revision: Option<u64>,
}

// ---------- Canonical Discriminated Entity Enum (All 38 Entities!) ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type")]
pub enum Entity {
    Site(SiteEntity),
    Building(BuildingEntity),
    Section(SectionEntity),
    Storey(StoreyEntity),
    GridAxis(GridAxisEntity),
    Space(SpaceEntity),
    Zone(ZoneEntity),
    Material(MaterialEntity),
    AssemblyType(AssemblyTypeEntity),
    ProfileType(ProfileTypeEntity),
    OpeningType(OpeningTypeEntity),
    CurtainWallType(CurtainWallTypeEntity),
    StairType(StairTypeEntity),
    FamilyType(FamilyTypeEntity),
    Wall(WallEntity),
    Opening(OpeningEntity),
    Slab(SlabEntity),
    Roof(RoofEntity),
    CurtainWall(CurtainWallEntity),
    Stair(StairEntity),
    Ramp(RampEntity),
    Railing(RailingEntity),
    Shaft(ShaftEntity),
    Covering(CoveringEntity),
    Column(ColumnEntity),
    Member(MemberEntity),
    Footing(FootingEntity),
    Reinforcement(ReinforcementEntity),
    MepSystem(MepSystemEntity),
    MepNode(MepNodeEntity),
    MepSegment(MepSegmentEntity),
    FamilyInstance(FamilyInstanceEntity),
    Group(GroupEntity),
    Terrain(TerrainEntity),
    SiteElement(SiteElementEntity),
    Mass(MassEntity),
    Phase(PhaseEntity),
    ModelLink(ModelLinkEntity),
}

impl Entity {
    pub fn id(&self) -> &str {
        match self {
            Self::Site(e) => &e.id,
            Self::Building(e) => &e.id,
            Self::Section(e) => &e.id,
            Self::Storey(e) => &e.id,
            Self::GridAxis(e) => &e.id,
            Self::Space(e) => &e.id,
            Self::Zone(e) => &e.id,
            Self::Material(e) => &e.id,
            Self::AssemblyType(e) => &e.id,
            Self::ProfileType(e) => &e.id,
            Self::OpeningType(e) => &e.id,
            Self::CurtainWallType(e) => &e.id,
            Self::StairType(e) => &e.id,
            Self::FamilyType(e) => &e.id,
            Self::Wall(e) => &e.id,
            Self::Opening(e) => &e.id,
            Self::Slab(e) => &e.id,
            Self::Roof(e) => &e.id,
            Self::CurtainWall(e) => &e.id,
            Self::Stair(e) => &e.id,
            Self::Ramp(e) => &e.id,
            Self::Railing(e) => &e.id,
            Self::Shaft(e) => &e.id,
            Self::Covering(e) => &e.id,
            Self::Column(e) => &e.id,
            Self::Member(e) => &e.id,
            Self::Footing(e) => &e.id,
            Self::Reinforcement(e) => &e.id,
            Self::MepSystem(e) => &e.id,
            Self::MepNode(e) => &e.id,
            Self::MepSegment(e) => &e.id,
            Self::FamilyInstance(e) => &e.id,
            Self::Group(e) => &e.id,
            Self::Terrain(e) => &e.id,
            Self::SiteElement(e) => &e.id,
            Self::Mass(e) => &e.id,
            Self::Phase(e) => &e.id,
            Self::ModelLink(e) => &e.id,
        }
    }

    pub fn entity_type(&self) -> EntityType {
        match self {
            Self::Site(_) => EntityType::Site,
            Self::Building(_) => EntityType::Building,
            Self::Section(_) => EntityType::Section,
            Self::Storey(_) => EntityType::Storey,
            Self::GridAxis(_) => EntityType::GridAxis,
            Self::Space(_) => EntityType::Space,
            Self::Zone(_) => EntityType::Zone,
            Self::Material(_) => EntityType::Material,
            Self::AssemblyType(_) => EntityType::AssemblyType,
            Self::ProfileType(_) => EntityType::ProfileType,
            Self::OpeningType(_) => EntityType::OpeningType,
            Self::CurtainWallType(_) => EntityType::CurtainWallType,
            Self::StairType(_) => EntityType::StairType,
            Self::FamilyType(_) => EntityType::FamilyType,
            Self::Wall(_) => EntityType::Wall,
            Self::Opening(_) => EntityType::Opening,
            Self::Slab(_) => EntityType::Slab,
            Self::Roof(_) => EntityType::Roof,
            Self::CurtainWall(_) => EntityType::CurtainWall,
            Self::Stair(_) => EntityType::Stair,
            Self::Ramp(_) => EntityType::Ramp,
            Self::Railing(_) => EntityType::Railing,
            Self::Shaft(_) => EntityType::Shaft,
            Self::Covering(_) => EntityType::Covering,
            Self::Column(_) => EntityType::Column,
            Self::Member(_) => EntityType::Member,
            Self::Footing(_) => EntityType::Footing,
            Self::Reinforcement(_) => EntityType::Reinforcement,
            Self::MepSystem(_) => EntityType::MepSystem,
            Self::MepNode(_) => EntityType::MepNode,
            Self::MepSegment(_) => EntityType::MepSegment,
            Self::FamilyInstance(_) => EntityType::FamilyInstance,
            Self::Group(_) => EntityType::Group,
            Self::Terrain(_) => EntityType::Terrain,
            Self::SiteElement(_) => EntityType::SiteElement,
            Self::Mass(_) => EntityType::Mass,
            Self::Phase(_) => EntityType::Phase,
            Self::ModelLink(_) => EntityType::ModelLink,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Site(e) => &e.name,
            Self::Building(e) => &e.name,
            Self::Section(e) => &e.name,
            Self::Storey(e) => &e.name,
            Self::GridAxis(e) => &e.name,
            Self::Space(e) => &e.name,
            Self::Zone(e) => &e.name,
            Self::Material(e) => &e.name,
            Self::AssemblyType(e) => &e.name,
            Self::ProfileType(e) => &e.name,
            Self::OpeningType(e) => &e.name,
            Self::CurtainWallType(e) => &e.name,
            Self::StairType(e) => &e.name,
            Self::FamilyType(e) => &e.name,
            Self::Wall(e) => &e.name,
            Self::Opening(e) => &e.name,
            Self::Slab(e) => &e.name,
            Self::Roof(e) => &e.name,
            Self::CurtainWall(e) => &e.name,
            Self::Stair(e) => &e.name,
            Self::Ramp(e) => &e.name,
            Self::Railing(e) => &e.name,
            Self::Shaft(e) => &e.name,
            Self::Covering(e) => &e.name,
            Self::Column(e) => &e.name,
            Self::Member(e) => &e.name,
            Self::Footing(e) => &e.name,
            Self::Reinforcement(e) => &e.name,
            Self::MepSystem(e) => &e.name,
            Self::MepNode(e) => &e.name,
            Self::MepSegment(e) => &e.name,
            Self::FamilyInstance(e) => &e.name,
            Self::Group(e) => &e.name,
            Self::Terrain(e) => &e.name,
            Self::SiteElement(e) => &e.name,
            Self::Mass(e) => &e.name,
            Self::Phase(e) => &e.name,
            Self::ModelLink(e) => &e.name,
        }
    }

    pub fn parent(&self) -> Option<&str> {
        match self {
            Self::Site(e) => e.parent.as_deref(),
            Self::Building(e) => e.parent.as_deref(),
            Self::Section(e) => e.parent.as_deref(),
            Self::Storey(e) => e.parent.as_deref(),
            Self::GridAxis(e) => e.parent.as_deref(),
            Self::Space(e) => e.parent.as_deref(),
            Self::Zone(e) => e.parent.as_deref(),
            Self::Material(e) => e.parent.as_deref(),
            Self::AssemblyType(e) => e.parent.as_deref(),
            Self::ProfileType(e) => e.parent.as_deref(),
            Self::OpeningType(e) => e.parent.as_deref(),
            Self::CurtainWallType(e) => e.parent.as_deref(),
            Self::StairType(e) => e.parent.as_deref(),
            Self::FamilyType(e) => e.parent.as_deref(),
            Self::Wall(e) => e.parent.as_deref(),
            Self::Opening(e) => e.parent.as_deref(),
            Self::Slab(e) => e.parent.as_deref(),
            Self::Roof(e) => e.parent.as_deref(),
            Self::CurtainWall(e) => e.parent.as_deref(),
            Self::Stair(e) => e.parent.as_deref(),
            Self::Ramp(e) => e.parent.as_deref(),
            Self::Railing(e) => e.parent.as_deref(),
            Self::Shaft(e) => e.parent.as_deref(),
            Self::Covering(e) => e.parent.as_deref(),
            Self::Column(e) => e.parent.as_deref(),
            Self::Member(e) => e.parent.as_deref(),
            Self::Footing(e) => e.parent.as_deref(),
            Self::Reinforcement(e) => e.parent.as_deref(),
            Self::MepSystem(e) => e.parent.as_deref(),
            Self::MepNode(e) => e.parent.as_deref(),
            Self::MepSegment(e) => e.parent.as_deref(),
            Self::FamilyInstance(e) => e.parent.as_deref(),
            Self::Group(e) => e.parent.as_deref(),
            Self::Terrain(e) => e.parent.as_deref(),
            Self::SiteElement(e) => e.parent.as_deref(),
            Self::Mass(e) => e.parent.as_deref(),
            Self::Phase(e) => e.parent.as_deref(),
            Self::ModelLink(e) => e.parent.as_deref(),
        }
    }

    pub fn meta(&self) -> &EntityMeta {
        match self {
            Self::Site(e) => &e.meta,
            Self::Building(e) => &e.meta,
            Self::Section(e) => &e.meta,
            Self::Storey(e) => &e.meta,
            Self::GridAxis(e) => &e.meta,
            Self::Space(e) => &e.meta,
            Self::Zone(e) => &e.meta,
            Self::Material(e) => &e.meta,
            Self::AssemblyType(e) => &e.meta,
            Self::ProfileType(e) => &e.meta,
            Self::OpeningType(e) => &e.meta,
            Self::CurtainWallType(e) => &e.meta,
            Self::StairType(e) => &e.meta,
            Self::FamilyType(e) => &e.meta,
            Self::Wall(e) => &e.meta,
            Self::Opening(e) => &e.meta,
            Self::Slab(e) => &e.meta,
            Self::Roof(e) => &e.meta,
            Self::CurtainWall(e) => &e.meta,
            Self::Stair(e) => &e.meta,
            Self::Ramp(e) => &e.meta,
            Self::Railing(e) => &e.meta,
            Self::Shaft(e) => &e.meta,
            Self::Covering(e) => &e.meta,
            Self::Column(e) => &e.meta,
            Self::Member(e) => &e.meta,
            Self::Footing(e) => &e.meta,
            Self::Reinforcement(e) => &e.meta,
            Self::MepSystem(e) => &e.meta,
            Self::MepNode(e) => &e.meta,
            Self::MepSegment(e) => &e.meta,
            Self::FamilyInstance(e) => &e.meta,
            Self::Group(e) => &e.meta,
            Self::Terrain(e) => &e.meta,
            Self::SiteElement(e) => &e.meta,
            Self::Mass(e) => &e.meta,
            Self::Phase(e) => &e.meta,
            Self::ModelLink(e) => &e.meta,
        }
    }

    pub fn type_id(&self) -> Option<&str> {
        match self {
            Self::Wall(e) => Some(&e.type_id),
            Self::Opening(e) => e.type_id.as_deref(),
            Self::Slab(e) => Some(&e.type_id),
            Self::Roof(e) => Some(&e.type_id),
            Self::CurtainWall(e) => Some(&e.type_id),
            Self::Stair(e) => Some(&e.type_id),
            Self::Ramp(e) => Some(&e.type_id),
            Self::Railing(e) => Some(&e.type_id),
            Self::Covering(e) => Some(&e.type_id),
            Self::Column(e) => Some(&e.type_id),
            Self::Member(e) => Some(&e.type_id),
            Self::Footing(e) => Some(&e.type_id),
            Self::MepSegment(e) => Some(&e.type_id),
            Self::FamilyInstance(e) => Some(&e.type_id),
            Self::Terrain(e) => e.type_id.as_deref(),
            Self::SiteElement(e) => e.type_id.as_deref(),
            Self::Site(_)
            | Self::Building(_)
            | Self::Section(_)
            | Self::Storey(_)
            | Self::GridAxis(_)
            | Self::Space(_)
            | Self::Zone(_)
            | Self::Material(_)
            | Self::AssemblyType(_)
            | Self::ProfileType(_)
            | Self::OpeningType(_)
            | Self::CurtainWallType(_)
            | Self::StairType(_)
            | Self::FamilyType(_)
            | Self::Shaft(_)
            | Self::Reinforcement(_)
            | Self::MepSystem(_)
            | Self::MepNode(_)
            | Self::Group(_)
            | Self::Mass(_)
            | Self::Phase(_)
            | Self::ModelLink(_) => None,
        }
    }

    pub fn vertical_span(&self) -> Option<(f64, &VerticalSpan)> {
        match self {
            Self::Wall(e) => Some((e.base_offset, &e.span)),
            Self::CurtainWall(e) => Some((e.base_offset, &e.span)),
            Self::Stair(e) => Some((e.base_offset, &e.span)),
            Self::Column(e) => Some((e.base_offset, &e.span)),
            _ => None,
        }
    }

    pub fn is_structural(&self) -> bool {
        match self {
            Self::Wall(e) => e.structural,
            Self::Slab(e) => e.structural,
            Self::Column(e) => e.structural,
            Self::Member(_) | Self::Footing(_) => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod cylinder_bounds {
    #![allow(clippy::expect_used)]
    use super::*;
    #[test]
    fn projects_end_disks_instead_of_padding_the_axis() {
        let cylinder = |axis| {
            SolidPrim::Cylinder {
                base: [0., 0., 1.],
                axis,
                height: 5.,
                radius: 1.,
                material_id: None,
            }
            .local_aabb()
        };
        let vertical = cylinder([0., 0., -2.]).expect("cylinder bounds");
        assert_eq!(vertical.min, [-1., -1., -4.]);
        assert_eq!(vertical.max, [1., 1., 1.]);
        let tilted = cylinder([3., 0., 4.]).expect("cylinder bounds");
        assert!((tilted.max[0] - 3.8).abs() < 1e-10);
        assert!((tilted.min[2] - 0.4).abs() < 1e-10);
        assert_eq!(tilted.min[1], -1.);
    }
}
