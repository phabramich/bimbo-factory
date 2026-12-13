use bimbo_schema::{
    AssemblyUsage, BuildingKind, ComponentCategory, ConnectorDef, CoveringKind, CoveringSurface,
    CurtainOverrides, Curve2, Curve3, Discipline, EntityId, EntityMeta, Excavation,
    FootingGeometry, FootingKind, GridLayoutRule, GroupKind, HeightField, HostPlacement,
    HostingMode, JoinPolicy, MassForm, MassOperation, MassUsage, MaterialCategory, MaterialLayer,
    MemberRole, MepDomain, MepNodeKind, MepSegmentKind, MepSystemSpecs, OpeningKind,
    OpeningOperation, OpeningPlacement, PhaseKind, Placement2, Placement3, Point2, Point3,
    Polygon2, PortRef, Profile2, ProfileUsage, RailingSource, RampPart, RebarSpec, Region2,
    RoofForm, SectionJustify, ShapeAsset, SiteElementKind, SiteGeometry, SlabKind, SlabSlope,
    SpaceFunction, StairConstruction, StairPart, StoreyKind, VerticalSpan, WallAlignment, WallSide,
    WorldPlacement, ZoneKind,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

fn default_one() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ResizeStoreyMode {
    #[default]
    Strict,
    CascadeAbove,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BatchItem {
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_ref: Option<String>,
    pub intent: Box<Intent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Intent {
    // ---------- Site & Datums ----------
    #[serde(rename_all = "camelCase")]
    UpdateSite {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        world: Option<Option<WorldPlacement>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        boundary: Option<Option<Region2>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateBuilding {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        #[serde(default)]
        placement: Placement2,
        #[serde(default)]
        kind: BuildingKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateBuilding {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<Placement2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<BuildingKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateSection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        building_id: EntityId,
        name: String,
        #[serde(default)]
        placement: Placement2,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section_code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateSection {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<Placement2>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        section_code: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateStorey {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        building_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section_id: Option<EntityId>,
        name: String,
        elevation: f64,
        height: f64,
        #[serde(default)]
        kind: StoreyKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateStorey {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevation: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<StoreyKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateGridAxis {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        building_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section_id: Option<EntityId>,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<Curve2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateGridAxis {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<Curve2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateSpace {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        name: String,
        function: SpaceFunction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<String>,
        geometry: Region2,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        unheated: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    BindSpaceWalls { id: EntityId, enabled: bool },
    #[serde(rename_all = "camelCase")]
    UpdateSpace {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        function: Option<SpaceFunction>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        number: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geometry: Option<Region2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unheated: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateZone {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        building_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section_id: Option<EntityId>,
        name: String,
        kind: ZoneKind,
        space_ids: Vec<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit_code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateZone {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ZoneKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space_ids: Option<Vec<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        unit_code: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        color: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    // ---------- Catalog / Types ----------
    #[serde(rename_all = "camelCase")]
    CreateMaterial {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        category: MaterialCategory,
        color: String,
        #[serde(default = "default_one")]
        opacity: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        density_kg_m3: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thermal_conductivity_wmk: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fire_class: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength_grade: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateMaterial {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<MaterialCategory>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<f64>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        density_kg_m3: Option<Option<f64>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        thermal_conductivity_wmk: Option<Option<f64>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        fire_class: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        strength_grade: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateAssemblyType {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        usage: AssemblyUsage,
        layers: Vec<MaterialLayer>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fire_rating: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        acoustic_rw_db: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateAssemblyType {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<AssemblyUsage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layers: Option<Vec<MaterialLayer>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        fire_rating: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        acoustic_rw_db: Option<Option<f64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateProfileType {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        usage: ProfileUsage,
        profile: Profile2,
        material_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roughness_m: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation_material_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateProfileType {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<ProfileUsage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<Profile2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_id: Option<EntityId>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        roughness_m: Option<Option<f64>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        insulation_material_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateOpeningType {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        kind: OpeningKind,
        default_width: f64,
        default_height: f64,
        #[serde(default)]
        default_sill: f64,
        #[serde(default)]
        operation: OpeningOperation,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_material_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        panel_material_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        family_type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fire_rating: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        u_value_wm2k: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        acoustic_rw_db: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateOpeningType {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<OpeningKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_width: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_sill: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operation: Option<OpeningOperation>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        frame_material_id: Option<Option<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        panel_material_id: Option<Option<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        family_type_id: Option<Option<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        fire_rating: Option<Option<String>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        u_value_wm2k: Option<Option<f64>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        acoustic_rw_db: Option<Option<f64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateCurtainWallType {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        u_grid: GridLayoutRule,
        v_grid: GridLayoutRule,
        mullion_profile_id: EntityId,
        transom_profile_id: EntityId,
        panel_assembly_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateCurtainWallType {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        u_grid: Option<GridLayoutRule>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        v_grid: Option<GridLayoutRule>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mullion_profile_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transom_profile_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        panel_assembly_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateStairType {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        #[serde(default)]
        construction: StairConstruction,
        min_tread: f64,
        max_riser: f64,
        waist_thickness: f64,
        material_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default_railing_profile_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateStairType {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        construction: Option<StairConstruction>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_tread: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_riser: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        waist_thickness: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_id: Option<EntityId>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        default_railing_profile_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateFamilyType {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        name: String,
        category: ComponentCategory,
        #[serde(default)]
        hosting: HostingMode,
        shape: ShapeAsset,
        #[serde(default)]
        connectors: Vec<ConnectorDef>,
        #[serde(default)]
        allow_scale_override: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ifc_class_hint: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateFamilyType {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<ComponentCategory>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hosting: Option<HostingMode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape: Option<ShapeAsset>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        connectors: Option<Vec<ConnectorDef>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allow_scale_override: Option<bool>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        ifc_class_hint: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    // ---------- Architecture (AR) ----------
    #[serde(rename_all = "camelCase")]
    CreateWall {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<Curve2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Point2>,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        alignment: WallAlignment,
        #[serde(default)]
        structural: bool,
        #[serde(default = "default_true")]
        room_bounding: bool,
        #[serde(default)]
        join_policy: JoinPolicy,
        #[serde(default)]
        slant_rad: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateWall {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<Curve2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<Point2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alignment: Option<WallAlignment>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        structural: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room_bounding: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join_policy: Option<JoinPolicy>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slant_rad: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateWallChain {
        storey_id: EntityId,
        type_id: EntityId,
        name_prefix: String,
        points: Vec<Point2>,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        alignment: WallAlignment,
        #[serde(default)]
        structural: bool,
        #[serde(default = "default_true")]
        room_bounding: bool,
        #[serde(default)]
        join_policy: JoinPolicy,
    },

    #[serde(rename_all = "camelCase")]
    CreateOpening {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wall_id: Option<EntityId>,
        name: String,
        kind: OpeningKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<OpeningPlacement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset_along_axis: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sill_height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        flip_facing: bool,
        #[serde(default)]
        flip_hand: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateOpening {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<OpeningKind>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        type_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<OpeningPlacement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset_along_axis: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sill_height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flip_facing: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flip_hand: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateSlab {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        kind: SlabKind,
        geometry: Region2,
        #[serde(default)]
        elevation_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slope: Option<SlabSlope>,
        #[serde(default)]
        structural: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateSlab {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<SlabKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geometry: Option<Region2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevation_offset: Option<f64>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        slope: Option<Option<SlabSlope>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        structural: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateRoof {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        #[serde(default)]
        elevation_offset: f64,
        form: RoofForm,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateRoof {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevation_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        form: Option<RoofForm>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateCurtainWall {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        curve: Curve2,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        overrides: CurtainOverrides,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateCurtainWall {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<Curve2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        overrides: Option<CurtainOverrides>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateStair {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        parts: Vec<StairPart>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateStair {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<Vec<StairPart>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateRamp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        #[serde(default)]
        base_offset: f64,
        parts: Vec<RampPart>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_allowed_slope: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateRamp {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<Vec<RampPart>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        max_allowed_slope: Option<Option<f64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateRailing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        height: f64,
        source: RailingSource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateRailing {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<RailingSource>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateShaft {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        building_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        section_id: Option<EntityId>,
        name: String,
        geometry: Region2,
        base_storey_id: EntityId,
        #[serde(default)]
        base_offset: f64,
        top_storey_id: EntityId,
        #[serde(default)]
        top_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateShaft {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geometry: Option<Region2>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_storey_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_storey_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    // ---------- Structure (KR) ----------
    #[serde(rename_all = "camelCase")]
    CreateColumn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        base: Point2,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_delta: Option<Point2>,
        #[serde(default)]
        rotation_z: f64,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default = "default_true")]
        structural: bool,
        #[serde(default = "default_true")]
        room_bounding: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateColumn {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<Point2>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        top_delta: Option<Option<Point2>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation_z: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        structural: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room_bounding: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateMember {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        role: MemberRole,
        curve: Curve3,
        #[serde(default)]
        roll_rad: f64,
        #[serde(default)]
        justify: SectionJustify,
        #[serde(default)]
        start_setback: f64,
        #[serde(default)]
        end_setback: f64,
        #[serde(default)]
        join_policy: JoinPolicy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateMember {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<MemberRole>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<Curve3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll_rad: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        justify: Option<SectionJustify>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_setback: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_setback: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join_policy: Option<JoinPolicy>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateFooting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        kind: FootingKind,
        #[serde(default)]
        elevation_offset: f64,
        geometry: FootingGeometry,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateFooting {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<FootingKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevation_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geometry: Option<FootingGeometry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    // ---------- Smart Authoring Intents (T1) ----------
    #[serde(rename_all = "camelCase")]
    ResizeStorey {
        storey_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_elevation: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_height: Option<f64>,
        #[serde(default)]
        mode: ResizeStoreyMode,
    },

    #[serde(rename_all = "camelCase")]
    CreateWallAlongGrid {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        grid_id: EntityId,
        type_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        start_t: f64,
        end_t: f64,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        alignment: WallAlignment,
        #[serde(default)]
        structural: bool,
        #[serde(default = "default_true")]
        room_bounding: bool,
        #[serde(default)]
        join_policy: JoinPolicy,
        #[serde(default)]
        slant_rad: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateColumnAtGrid {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        grid_a_id: EntityId,
        grid_b_id: EntityId,
        type_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        rotation_z: f64,
        #[serde(default = "default_true")]
        structural: bool,
        #[serde(default = "default_true")]
        room_bounding: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    CreateRoomWithWalls {
        storey_id: EntityId,
        polygon: Polygon2,
        wall_type_id: EntityId,
        #[serde(default)]
        base_offset: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        span: Option<VerticalSpan>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
        #[serde(default)]
        alignment: WallAlignment,
        space_name: String,
        space_function: SpaceFunction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space_number: Option<String>,
        #[serde(default)]
        unheated: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wall_name_prefix: Option<String>,
    },

    #[serde(rename_all = "camelCase")]
    CutOpeningInSlab {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        slab_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        geometry: Region2,
        kind: OpeningKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    #[serde(rename_all = "camelCase")]
    DetectSpacesFromWalls {
        storey_id: EntityId,
        default_function: SpaceFunction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<f64>,
    },

    // ---------- Universal Placed Families (Tier 2) ----------
    #[serde(rename_all = "camelCase")]
    PlaceFamilyInstance {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        #[serde(alias = "familyTypeId")]
        type_id: EntityId,
        name: String,
        placement: HostPlacement,
        #[serde(default)]
        mirrored: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_override_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateFamilyInstance {
        id: EntityId,
        #[serde(
            default,
            alias = "familyTypeId",
            skip_serializing_if = "Option::is_none"
        )]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<HostPlacement>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mirrored: Option<bool>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        material_override_id: Option<Option<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        scale: Option<Option<Point3>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    PlaceOnWallFace {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        #[serde(alias = "familyTypeId")]
        type_id: EntityId,
        wall_id: EntityId,
        name: String,
        offset_along_curve: f64,
        elevation_from_base: f64,
        #[serde(default)]
        side: WallSide,
        #[serde(default)]
        rotation_in_plane: f64,
        #[serde(default)]
        mirrored: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_override_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    PlaceOnSurface {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        #[serde(alias = "familyTypeId")]
        type_id: EntityId,
        host_id: EntityId,
        name: String,
        xy: Point2,
        #[serde(default)]
        z_offset: f64,
        #[serde(default)]
        rotation_z: f64,
        #[serde(default)]
        mirrored: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_override_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    // ---------- MEP Engineering Graph (Tier 3) ----------
    #[serde(rename_all = "camelCase")]
    CreateMepSystem {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        domain: MepDomain,
        color: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_instance_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        specs: Option<MepSystemSpecs>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateMepSystem {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        domain: Option<MepDomain>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        source_instance_id: Option<Option<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        specs: Option<Option<MepSystemSpecs>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateMepNode {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        system_id: EntityId,
        name: String,
        position: Point3,
        #[serde(default)]
        kind: MepNodeKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        storey_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port_ref: Option<PortRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fitting_instance_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateMepNode {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<MepNodeKind>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        storey_id: Option<Option<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        port_ref: Option<Option<PortRef>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        fitting_instance_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateMepSegment {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        system_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        kind: MepSegmentKind,
        #[serde(alias = "profileTypeId")]
        type_id: EntityId,
        start_node_id: EntityId,
        end_node_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mid_point: Option<Point3>,
        #[serde(default)]
        roll_rad: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation_thickness: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hosted_in_carrier_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateMepSegment {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<MepSegmentKind>,
        #[serde(
            default,
            alias = "profileTypeId",
            skip_serializing_if = "Option::is_none"
        )]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_node_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_node_id: Option<EntityId>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        mid_point: Option<Option<Point3>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roll_rad: Option<f64>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        insulation_thickness: Option<Option<f64>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        hosted_in_carrier_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    RouteMepPolyline {
        system_id: EntityId,
        kind: MepSegmentKind,
        #[serde(alias = "profileTypeId")]
        type_id: EntityId,
        #[serde(default)]
        points: Vec<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_node_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_node_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        storey_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation_thickness: Option<f64>,
        #[serde(default)]
        roll_rad: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hosted_in_carrier_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    BranchFromSegment {
        segment_id: EntityId,
        #[serde(
            default,
            alias = "splitParamT",
            alias = "paramT",
            skip_serializing_if = "Option::is_none"
        )]
        split_at_t: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        split_point: Option<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_node_kind: Option<MepNodeKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch_kind: Option<MepSegmentKind>,
        #[serde(alias = "typeId")]
        branch_type_id: EntityId,
        branch_points: Vec<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_node_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation_thickness: Option<f64>,
    },
    #[serde(rename_all = "camelCase")]
    AttachMepPort {
        node_id: EntityId,
        port_ref: PortRef,
    },
    #[serde(rename_all = "camelCase")]
    ConnectEquipment {
        system_id: EntityId,
        from: PortRef,
        to: PortRef,
        #[serde(default)]
        waypoints: Vec<Point3>,
        kind: MepSegmentKind,
        #[serde(alias = "profileTypeId")]
        type_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation_thickness: Option<f64>,
        #[serde(default)]
        roll_rad: f64,
    },
    #[serde(rename_all = "camelCase")]
    CreateRiserAcrossStoreys {
        system_id: EntityId,
        xy: Point2,
        from_storey_id: EntityId,
        to_storey_id: EntityId,
        kind: MepSegmentKind,
        #[serde(alias = "profileTypeId")]
        type_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tap_offset_z: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation_thickness: Option<f64>,
    },
    #[serde(rename_all = "camelCase")]
    PlaceInlineOnSegment {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        storey_id: Option<EntityId>,
        segment_id: EntityId,
        param_t: f64,
        #[serde(alias = "familyTypeId")]
        type_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default)]
        roll_rad: f64,
        #[serde(default)]
        mirrored: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_override_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<Point3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },

    // ---------- Site, Covering, Rebar, Massing, Groups & Lifecycle (Tier 4) ----------
    #[serde(rename_all = "camelCase")]
    CreateCovering {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        storey_id: EntityId,
        type_id: EntityId,
        name: String,
        kind: CoveringKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host_id: Option<EntityId>,
        surface: CoveringSurface,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateCovering {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<CoveringKind>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        host_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<CoveringSurface>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateReinforcement {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(alias = "parentId")]
        host_id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        material_id: EntityId,
        diameter: f64,
        grade: String,
        spec: RebarSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateReinforcement {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diameter: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grade: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spec: Option<RebarSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateGroup {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        #[serde(default)]
        kind: GroupKind,
        member_ids: Vec<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateGroup {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<GroupKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        member_ids: Option<Vec<EntityId>>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        template_key: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateTerrain {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        surface: HeightField,
        base_thickness: f64,
        #[serde(default)]
        excavations: Vec<Excavation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateTerrain {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        type_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<HeightField>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_thickness: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        excavations: Option<Vec<Excavation>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateSiteElement {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        kind: SiteElementKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        type_id: Option<EntityId>,
        geometry: SiteGeometry,
        #[serde(default)]
        elevation_offset: f64,
        #[serde(default)]
        drape_on_terrain: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateSiteElement {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<SiteElementKind>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        type_id: Option<Option<EntityId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geometry: Option<SiteGeometry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevation_offset: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drape_on_terrain: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateMass {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        #[serde(default)]
        operation: MassOperation,
        #[serde(default)]
        usage: MassUsage,
        form: MassForm,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nominal_depth: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateMass {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operation: Option<MassOperation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<MassUsage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        form: Option<MassForm>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        nominal_depth: Option<Option<f64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreatePhase {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        order: u32,
        kind: PhaseKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdatePhase {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        order: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<PhaseKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    CreateModelLink {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<EntityId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_id: Option<EntityId>,
        name: String,
        uri: String,
        #[serde(default)]
        discipline: Discipline,
        placement: Placement3,
        #[serde(default = "default_true")]
        read_only: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pinned_revision: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateModelLink {
        id: EntityId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uri: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discipline: Option<Discipline>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<Placement3>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        read_only: Option<bool>,
        #[serde(
            default,
            deserialize_with = "deserialize_double_option",
            skip_serializing_if = "Option::is_none"
        )]
        pinned_revision: Option<Option<u64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meta: Option<EntityMeta>,
    },
    #[serde(rename_all = "camelCase")]
    SyncGroupFromTemplate {
        source_group_id: EntityId,
        target_parent_id: EntityId,
        offset: Point3,
        #[serde(default)]
        rotation_z: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template_key: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    AddTerrainPoints {
        terrain_id: EntityId,
        points: Vec<Point3>,
        #[serde(default)]
        breaklines: Vec<[Point3; 2]>,
    },
    #[serde(rename_all = "camelCase")]
    ExcavateTerrain {
        terrain_id: EntityId,
        geometry: Region2,
        bottom_elevation: f64,
    },

    // ---------- Interactive Authoring Transforms ----------
    #[serde(rename_all = "camelCase")]
    MoveEntity {
        entity_id: EntityId,
        delta: Point3,
        #[serde(default)]
        stretch_connected: bool,
    },
    #[serde(rename_all = "camelCase")]
    PushPullEntity {
        entity_id: EntityId,
        delta_height: f64,
    },

    // ---------- Generic Delete & Batch ----------
    #[serde(rename_all = "camelCase")]
    DeleteEntity {
        id: EntityId,
        #[serde(default = "default_true")]
        cascade: bool,
    },
    #[serde(rename_all = "camelCase")]
    Batch { items: Vec<BatchItem> },
}

impl Intent {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::UpdateSite { .. } => "updateSite",
            Self::CreateBuilding { .. } => "createBuilding",
            Self::UpdateBuilding { .. } => "updateBuilding",
            Self::CreateSection { .. } => "createSection",
            Self::UpdateSection { .. } => "updateSection",
            Self::CreateStorey { .. } => "createStorey",
            Self::UpdateStorey { .. } => "updateStorey",
            Self::CreateGridAxis { .. } => "createGridAxis",
            Self::UpdateGridAxis { .. } => "updateGridAxis",
            Self::CreateSpace { .. } => "createSpace",
            Self::BindSpaceWalls { .. } => "bindSpaceWalls",
            Self::UpdateSpace { .. } => "updateSpace",
            Self::CreateZone { .. } => "createZone",
            Self::UpdateZone { .. } => "updateZone",
            Self::CreateMaterial { .. } => "createMaterial",
            Self::UpdateMaterial { .. } => "updateMaterial",
            Self::CreateAssemblyType { .. } => "createAssemblyType",
            Self::UpdateAssemblyType { .. } => "updateAssemblyType",
            Self::CreateProfileType { .. } => "createProfileType",
            Self::UpdateProfileType { .. } => "updateProfileType",
            Self::CreateOpeningType { .. } => "createOpeningType",
            Self::UpdateOpeningType { .. } => "updateOpeningType",
            Self::CreateCurtainWallType { .. } => "createCurtainWallType",
            Self::UpdateCurtainWallType { .. } => "updateCurtainWallType",
            Self::CreateStairType { .. } => "createStairType",
            Self::UpdateStairType { .. } => "updateStairType",
            Self::CreateFamilyType { .. } => "createFamilyType",
            Self::UpdateFamilyType { .. } => "updateFamilyType",
            Self::CreateWall { .. } => "createWall",
            Self::UpdateWall { .. } => "updateWall",
            Self::CreateWallChain { .. } => "createWallChain",
            Self::CreateOpening { .. } => "createOpening",
            Self::UpdateOpening { .. } => "updateOpening",
            Self::CreateSlab { .. } => "createSlab",
            Self::UpdateSlab { .. } => "updateSlab",
            Self::CreateRoof { .. } => "createRoof",
            Self::UpdateRoof { .. } => "updateRoof",
            Self::CreateCurtainWall { .. } => "createCurtainWall",
            Self::UpdateCurtainWall { .. } => "updateCurtainWall",
            Self::CreateStair { .. } => "createStair",
            Self::UpdateStair { .. } => "updateStair",
            Self::CreateRamp { .. } => "createRamp",
            Self::UpdateRamp { .. } => "updateRamp",
            Self::CreateRailing { .. } => "createRailing",
            Self::UpdateRailing { .. } => "updateRailing",
            Self::CreateShaft { .. } => "createShaft",
            Self::UpdateShaft { .. } => "updateShaft",
            Self::CreateColumn { .. } => "createColumn",
            Self::UpdateColumn { .. } => "updateColumn",
            Self::CreateMember { .. } => "createMember",
            Self::UpdateMember { .. } => "updateMember",
            Self::CreateFooting { .. } => "createFooting",
            Self::UpdateFooting { .. } => "updateFooting",
            Self::ResizeStorey { .. } => "resizeStorey",
            Self::CreateWallAlongGrid { .. } => "createWallAlongGrid",
            Self::CreateColumnAtGrid { .. } => "createColumnAtGrid",
            Self::CreateRoomWithWalls { .. } => "createRoomWithWalls",
            Self::CutOpeningInSlab { .. } => "cutOpeningInSlab",
            Self::DetectSpacesFromWalls { .. } => "detectSpacesFromWalls",
            Self::PlaceFamilyInstance { .. } => "placeFamilyInstance",
            Self::UpdateFamilyInstance { .. } => "updateFamilyInstance",
            Self::PlaceOnWallFace { .. } => "placeOnWallFace",
            Self::PlaceOnSurface { .. } => "placeOnSurface",
            Self::CreateMepSystem { .. } => "createMepSystem",
            Self::UpdateMepSystem { .. } => "updateMepSystem",
            Self::CreateMepNode { .. } => "createMepNode",
            Self::UpdateMepNode { .. } => "updateMepNode",
            Self::CreateMepSegment { .. } => "createMepSegment",
            Self::UpdateMepSegment { .. } => "updateMepSegment",
            Self::RouteMepPolyline { .. } => "routeMepPolyline",
            Self::BranchFromSegment { .. } => "branchFromSegment",
            Self::AttachMepPort { .. } => "attachMepPort",
            Self::ConnectEquipment { .. } => "connectEquipment",
            Self::CreateRiserAcrossStoreys { .. } => "createRiserAcrossStoreys",
            Self::PlaceInlineOnSegment { .. } => "placeInlineOnSegment",
            Self::CreateCovering { .. } => "createCovering",
            Self::UpdateCovering { .. } => "updateCovering",
            Self::CreateReinforcement { .. } => "createReinforcement",
            Self::UpdateReinforcement { .. } => "updateReinforcement",
            Self::CreateGroup { .. } => "createGroup",
            Self::UpdateGroup { .. } => "updateGroup",
            Self::CreateTerrain { .. } => "createTerrain",
            Self::UpdateTerrain { .. } => "updateTerrain",
            Self::CreateSiteElement { .. } => "createSiteElement",
            Self::UpdateSiteElement { .. } => "updateSiteElement",
            Self::CreateMass { .. } => "createMass",
            Self::UpdateMass { .. } => "updateMass",
            Self::CreatePhase { .. } => "createPhase",
            Self::UpdatePhase { .. } => "updatePhase",
            Self::CreateModelLink { .. } => "createModelLink",
            Self::UpdateModelLink { .. } => "updateModelLink",
            Self::SyncGroupFromTemplate { .. } => "syncGroupFromTemplate",
            Self::AddTerrainPoints { .. } => "addTerrainPoints",
            Self::ExcavateTerrain { .. } => "excavateTerrain",
            Self::MoveEntity { .. } => "moveEntity",
            Self::PushPullEntity { .. } => "pushPullEntity",
            Self::DeleteEntity { .. } => "deleteEntity",
            Self::Batch { .. } => "batch",
        }
    }

    pub fn can_bind_ref(&self) -> bool {
        matches!(
            self,
            Self::CreateBuilding { .. }
                | Self::CreateSection { .. }
                | Self::CreateStorey { .. }
                | Self::CreateGridAxis { .. }
                | Self::CreateSpace { .. }
                | Self::CreateZone { .. }
                | Self::CreateMaterial { .. }
                | Self::CreateAssemblyType { .. }
                | Self::CreateProfileType { .. }
                | Self::CreateOpeningType { .. }
                | Self::CreateCurtainWallType { .. }
                | Self::CreateStairType { .. }
                | Self::CreateFamilyType { .. }
                | Self::CreateWall { .. }
                | Self::CreateOpening { .. }
                | Self::CreateSlab { .. }
                | Self::CreateRoof { .. }
                | Self::CreateCurtainWall { .. }
                | Self::CreateStair { .. }
                | Self::CreateRamp { .. }
                | Self::CreateRailing { .. }
                | Self::CreateShaft { .. }
                | Self::CreateColumn { .. }
                | Self::CreateMember { .. }
                | Self::CreateFooting { .. }
                | Self::CreateWallAlongGrid { .. }
                | Self::CreateColumnAtGrid { .. }
                | Self::CutOpeningInSlab { .. }
                | Self::PlaceFamilyInstance { .. }
                | Self::PlaceOnWallFace { .. }
                | Self::PlaceOnSurface { .. }
                | Self::CreateMepSystem { .. }
                | Self::CreateMepNode { .. }
                | Self::CreateMepSegment { .. }
                | Self::RouteMepPolyline { .. }
                | Self::BranchFromSegment { .. }
                | Self::ConnectEquipment { .. }
                | Self::CreateRiserAcrossStoreys { .. }
                | Self::PlaceInlineOnSegment { .. }
                | Self::CreateCovering { .. }
                | Self::CreateReinforcement { .. }
                | Self::CreateGroup { .. }
                | Self::CreateTerrain { .. }
                | Self::CreateSiteElement { .. }
                | Self::CreateMass { .. }
                | Self::CreatePhase { .. }
                | Self::CreateModelLink { .. }
                | Self::SyncGroupFromTemplate { .. }
        )
    }
}
