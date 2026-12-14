//! Layer 1: canonical `bimbo` BIM format contract (`v0.2.0`), geometry, transactions,
//! `ModelIndex`, hard validation, migration, and JSON Schema.

mod area;
pub mod boundary;
pub mod entities;
pub mod enums;
pub mod geometry;
pub mod index;
pub mod json_schema;
pub mod migrate;
pub mod model;
pub mod transaction;
pub mod validate;

pub const BIMBO_FORMAT: &str = "bimbo";
pub const BIMBO_VERSION: &str = "0.5.0";
pub const EPS: f64 = 1e-6;
pub const MIN_SEGMENT_LEN: f64 = 1e-4;
pub const MIN_POLYGON_AREA: f64 = 1e-6;
pub const MAX_ARC_BULGE: f64 = 100.0;

pub use area::{polygon_difference_area, polygon_difference_cells};
pub use entities::{
    AssemblyTypeEntity, BoundaryWall, BuildingEntity, ClassificationRef, ColumnEntity,
    ConnectorDef, ConnectorSpecs, CoveringEntity, CoveringSurface, CurtainGridEdgeRef,
    CurtainOverrides, CurtainPanelOverride, CurtainPanelReplacement, CurtainWallEntity,
    CurtainWallTypeEntity, Entity, EntityId, EntityMeta, Excavation, ExternalRef,
    FamilyInstanceEntity, FamilyTypeEntity, FootingEntity, FootingGeometry, GridAxisEntity,
    GridLayoutRule, GroupEntity, HostPlacement, LinearArray, MassEntity, MassForm, MaterialEntity,
    MaterialLayer, MemberEntity, MepNodeEntity, MepSegmentEntity, MepSystemEntity, MepSystemSpecs,
    ModelLinkEntity, OpeningEntity, OpeningPlacement, OpeningTypeEntity, PhaseEntity, PhaseSpan,
    PortRef, ProfileTypeEntity, RailingEntity, RailingSource, RampEntity, RampPart, RebarSpec,
    ReinforcementEntity, RoofEdgeOverride, RoofEntity, RoofFacet, RoofForm, SectionEntity,
    ShaftEntity, ShapeAsset, SiteElementEntity, SiteEntity, SiteGeometry, SlabEntity, SlabSlope,
    SolidPrim, SpaceEntity, StairEntity, StairPart, StairTypeEntity, StoreyEntity, TerrainEntity,
    WallEntity, ZoneEntity,
};
pub use enums::{
    AssemblyUsage, BrepFormat, BuildingKind, ClassificationSystem, ComponentCategory, CoveringKind,
    Discipline, EntityType, FlowDirection, FootingKind, GroupKind, HostingMode, JoinPolicy,
    LayerRole, MassOperation, MassUsage, MaterialCategory, MemberRole, MepDomain, MepNodeKind,
    MepSegmentKind, MeshFormat, OpeningKind, OpeningOperation, PhaseKind, ProfileUsage,
    SectionJustify, SiteElementKind, SlabKind, SpaceFunction, StairConstruction, StoreyKind,
    WallAlignment, WallSide, ZoneKind,
};
pub use geometry::{
    compose_placement2, compose_placement2_with_placement3, dist2, dist3, is_valid_sha256_hex,
    placement3_to_mat4, point_in_polygon, point_in_ring, point_on_ring_boundary, point_on_segment,
    point_strictly_in_ring, polygon_area, quat_from_z_angle, quat_identity, quat_mul, quat_norm,
    quat_rotate_point3, ring_signed_area, segments_properly_intersect, segments_touch_or_intersect,
    transform_point2, transform_point3, transform_point3_by_placement3, Aabb2, Aabb3, Curve2,
    Curve3, CurveLoop2, HeightField, Placement2, Placement3, Point2, Point3, Polygon2, Profile2,
    Quat, Region2, VerticalSpan, WorldPlacement,
};
pub use index::ModelIndex;
pub use json_schema::{entity_json_schema, model_json_schema, patch_transaction_json_schema};
pub use migrate::{migrate_to_current, migrate_v01_to_v02, MigrationError};
pub use model::BimboModel;
pub use transaction::{
    apply_patch, collect_touched_ids, compute_inverse_patch, diff_models_as_patch, PatchError,
    PatchOp, PatchTransaction,
};
pub use validate::{
    is_valid_hex_color, validate_entity_id, validate_model, ValidationError, ValidationErrorCode,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::collections::BTreeMap;
    use std::f64::consts::{FRAC_PI_2, PI};
    use std::sync::Arc;

    use serde_json::json;

    use super::*;

    fn add(m: &mut BimboModel, e: Entity) {
        m.entities.insert(e.id().to_owned(), Arc::new(e));
    }

    fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: Vec::new(),
        })
    }

    /// Valid model containing all 25 v0.2.0 entity types.
    fn sample_full_v02_model() -> BimboModel {
        let mut m = BimboModel::empty_site("site:main", "Main Site");

        add(
            &mut m,
            Entity::Material(MaterialEntity {
                id: "mat:concrete".into(),
                name: "Concrete B25".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#BFBFBF".into(),
                opacity: 1.0,
                density_kg_m3: Some(2400.0),
                thermal_conductivity_wmk: Some(1.7),
                fire_class: Some("A1".into()),
                strength_grade: Some("B25".into()),
            }),
        );
        add(
            &mut m,
            Entity::Material(MaterialEntity {
                id: "mat:steel".into(),
                name: "Steel S355".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Steel,
                color: "#607080".into(),
                opacity: 1.0,
                density_kg_m3: Some(7850.0),
                thermal_conductivity_wmk: None,
                fire_class: Some("A1".into()),
                strength_grade: Some("S355".into()),
            }),
        );
        add(
            &mut m,
            Entity::Material(MaterialEntity {
                id: "mat:glass".into(),
                name: "Glazing".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Glass,
                color: "#88CCEE".into(),
                opacity: 0.4,
                density_kg_m3: Some(2500.0),
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
        );

        // AssemblyTypes: wall, slab, roof
        add(
            &mut m,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:wall200".into(),
                name: "Wall 200".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:concrete".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: Some("REI-90".into()),
                acoustic_rw_db: Some(52.0),
            }),
        );
        add(
            &mut m,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:slab250".into(),
                name: "Slab 250".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Slab,
                layers: vec![MaterialLayer {
                    material_id: "mat:concrete".into(),
                    thickness: 0.25,
                    role: LayerRole::Structure,
                }],
                fire_rating: Some("REI-60".into()),
                acoustic_rw_db: None,
            }),
        );
        add(
            &mut m,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:roof300".into(),
                name: "Roof 300".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Roof,
                layers: vec![MaterialLayer {
                    material_id: "mat:concrete".into(),
                    thickness: 0.3,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
        );
        add(
            &mut m,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:glazing".into(),
                name: "Curtain Panel".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Covering,
                layers: vec![MaterialLayer {
                    material_id: "mat:glass".into(),
                    thickness: 0.04,
                    role: LayerRole::Cladding,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
        );

        // ProfileTypes: structural, mullion, railing
        add(
            &mut m,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:col400".into(),
                name: "Column 400x400".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::Rect {
                    width: 0.4,
                    height: 0.4,
                },
                material_id: "mat:concrete".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add(
            &mut m,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:ibeam".into(),
                name: "IPE 300".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::IShape {
                    width: 0.15,
                    height: 0.3,
                    web_thickness: 0.0071,
                    flange_thickness: 0.0107,
                    fillet_radius: Some(0.015),
                },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add(
            &mut m,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:mullion".into(),
                name: "Mullion 60x120".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Mullion,
                profile: Profile2::HollowRect {
                    width: 0.06,
                    height: 0.12,
                    wall_thickness: 0.004,
                },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add(
            &mut m,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:rail".into(),
                name: "Handrail 50".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Railing,
                profile: Profile2::Circle { radius: 0.025 },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );

        add(
            &mut m,
            Entity::OpeningType(OpeningTypeEntity {
                id: "otype:door900".into(),
                name: "Door 900x2100".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                default_width: 0.9,
                default_height: 2.1,
                default_sill: 0.0,
                operation: OpeningOperation::SingleSwing,
                frame_material_id: Some("mat:steel".into()),
                panel_material_id: None,
                family_type_id: None,
                fire_rating: Some("EI-30".into()),
                u_value_wm2k: None,
                acoustic_rw_db: Some(32.0),
            }),
        );
        add(
            &mut m,
            Entity::CurtainWallType(CurtainWallTypeEntity {
                id: "cwtype:std".into(),
                name: "Standard Facade".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                u_grid: GridLayoutRule::FixedDistance { spacing: 1.5 },
                v_grid: GridLayoutRule::FixedCount { count: 2 },
                mullion_profile_id: "prof:mullion".into(),
                transom_profile_id: "prof:mullion".into(),
                panel_assembly_id: "asm:glazing".into(),
            }),
        );
        add(
            &mut m,
            Entity::StairType(StairTypeEntity {
                id: "sttype:mono".into(),
                name: "Monolithic Stair".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                construction: StairConstruction::Monolithic,
                min_tread: 0.28,
                max_riser: 0.18,
                waist_thickness: 0.18,
                material_id: "mat:concrete".into(),
                default_railing_profile_id: Some("prof:rail".into()),
            }),
        );

        // Building + Section + 2 Storeys + GridAxis + Zone + Shaft
        add(
            &mut m,
            Entity::Building(BuildingEntity {
                id: "bldg:1".into(),
                name: "Complex A".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
        );
        add(
            &mut m,
            Entity::Section(SectionEntity {
                id: "sect:1".into(),
                name: "Section 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2 {
                    position: [10.0, 0.0, 0.0],
                    rotation_z: 0.0,
                },
                section_code: Some("S-1".into()),
            }),
        );
        add(
            &mut m,
            Entity::GridAxis(GridAxisEntity {
                id: "grid:a".into(),
                name: "A".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                curve: Curve2::Line {
                    start: [0.0, 0.0],
                    end: [0.0, 12.0],
                },
            }),
        );
        add(
            &mut m,
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "Level 1".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
        );
        add(
            &mut m,
            Entity::Storey(StoreyEntity {
                id: "storey:2".into(),
                name: "Level 2".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                elevation: 3.0,
                height: 3.0,
                kind: StoreyKind::Typical,
            }),
        );
        add(
            &mut m,
            Entity::Space(SpaceEntity {
                boundary_walls: Vec::new(),
                id: "space:1".into(),
                name: "Living".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("R-101".into()),
                    ..EntityMeta::default()
                },
                function: SpaceFunction::Living,
                number: Some("101".into()),
                geometry: rect_region(0.2, 0.2, 5.8, 4.8),
                base_offset: 0.0,
                height: 2.75,
                unheated: false,
            }),
        );
        add(
            &mut m,
            Entity::Zone(ZoneEntity {
                id: "zone:apt1".into(),
                name: "Apartment 1".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                kind: ZoneKind::Apartment,
                space_ids: vec!["space:1".into()],
                unit_code: Some("APT-1".into()),
                color: Some("#FFEEAA".into()),
            }),
        );
        add(
            &mut m,
            Entity::Shaft(ShaftEntity {
                id: "shaft:1".into(),
                name: "Elevator Shaft".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                geometry: rect_region(6.0, 1.0, 8.0, 3.0),
                base_storey_id: "storey:1".into(),
                base_offset: -0.5,
                top_storey_id: "storey:2".into(),
                top_offset: 3.0,
            }),
        );

        // AR elements on storey:1
        add(
            &mut m,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "South Wall".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("W-01".into()),
                    ..EntityMeta::default()
                },
                type_id: "asm:wall200".into(),
                curve: Curve2::Line {
                    start: [0.0, 0.0],
                    end: [10.0, 0.0],
                },
                base_offset: 0.0,
                span: VerticalSpan::ToStorey {
                    top_storey_id: "storey:2".into(),
                    top_offset: -0.25,
                },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        add(
            &mut m,
            Entity::Opening(OpeningEntity {
                id: "open:door1".into(),
                name: "Entry Door".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: Some("otype:door900".into()),
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 2.0,
                    sill_height: 0.0,
                    width: 0.9,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: true,
            }),
        );
        add(
            &mut m,
            Entity::Slab(SlabEntity {
                id: "slab:1".into(),
                name: "Ground Slab".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:slab250".into(),
                kind: SlabKind::Floor,
                geometry: rect_region(0.0, 0.0, 10.0, 8.0),
                elevation_offset: 0.0,
                slope: None,
                structural: true,
            }),
        );
        add(
            &mut m,
            Entity::Opening(OpeningEntity {
                id: "open:hatch1".into(),
                name: "Floor Hatch".into(),
                parent: Some("slab:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Void,
                type_id: None,
                placement: OpeningPlacement::Planar {
                    geometry: rect_region(1.0, 1.0, 2.0, 2.0),
                },
                flip_facing: false,
                flip_hand: false,
            }),
        );
        add(
            &mut m,
            Entity::Roof(RoofEntity {
                id: "roof:1".into(),
                name: "Main Roof".into(),
                parent: Some("storey:2".into()),
                meta: EntityMeta::default(),
                type_id: "asm:roof300".into(),
                elevation_offset: 3.0,
                form: RoofForm::Footprint {
                    geometry: rect_region(0.0, 0.0, 10.0, 8.0),
                    default_slope_rad: 0.4,
                    default_overhang: 0.5,
                    edge_overrides: vec![RoofEdgeOverride {
                        edge_index: 0,
                        slope_rad: None,
                        overhang: None,
                        is_gable: true,
                    }],
                },
            }),
        );
        add(
            &mut m,
            Entity::CurtainWall(CurtainWallEntity {
                id: "cw:1".into(),
                name: "East Facade".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "cwtype:std".into(),
                curve: Curve2::Arc {
                    start: [10.0, 0.0],
                    end: [10.0, 6.0],
                    bulge: 0.25,
                },
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                overrides: CurtainOverrides::default(),
            }),
        );
        add(
            &mut m,
            Entity::Stair(StairEntity {
                id: "stair:1".into(),
                name: "Main Stair".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "sttype:mono".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                parts: vec![
                    StairPart::Flight {
                        path: Curve2::line([3.0, 2.0], [7.5, 2.0]),
                        width: 1.2,
                        riser_count: 16,
                        start_z: 0.0,
                        end_z: 3.0,
                    },
                    StairPart::Landing {
                        geometry: rect_region(7.5, 1.4, 9.0, 2.6),
                        elevation_z: 3.0,
                        thickness: Some(0.2),
                    },
                ],
            }),
        );
        add(
            &mut m,
            Entity::Ramp(RampEntity {
                id: "ramp:1".into(),
                name: "Entry Ramp".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:slab250".into(),
                base_offset: -0.5,
                parts: vec![RampPart::Run {
                    path: Curve2::line([0.0, -3.0], [5.0, -3.0]),
                    width: 1.2,
                    start_z: -0.5,
                    end_z: 0.0,
                }],
                max_allowed_slope: Some(0.08),
            }),
        );
        add(
            &mut m,
            Entity::Railing(RailingEntity {
                id: "rail:1".into(),
                name: "Stair Rail".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:rail".into(),
                height: 1.0,
                source: RailingSource::Hosted {
                    host_id: "stair:1".into(),
                    side: WallSide::Left,
                    offset: 0.05,
                },
            }),
        );

        // KR elements
        add(
            &mut m,
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "Col A1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("K-1".into()),
                    ..EntityMeta::default()
                },
                type_id: "prof:col400".into(),
                base: [0.0, 0.0],
                top_delta: None,
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::ToStorey {
                    top_storey_id: "storey:2".into(),
                    top_offset: -0.25,
                },
                structural: true,
                room_bounding: true,
            }),
        );
        add(
            &mut m,
            Entity::Member(MemberEntity {
                id: "mem:1".into(),
                name: "Beam B1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:ibeam".into(),
                role: MemberRole::Beam,
                curve: Curve3::Line {
                    start: [0.0, 0.0, 2.75],
                    end: [6.0, 0.0, 2.75],
                },
                roll_rad: 0.0,
                justify: SectionJustify::Top,
                start_setback: 0.2,
                end_setback: 0.2,
                join_policy: JoinPolicy::Auto,
            }),
        );
        add(
            &mut m,
            Entity::Footing(FootingEntity {
                id: "foot:1".into(),
                name: "Pad F1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                kind: FootingKind::Pad,
                type_id: "prof:col400".into(),
                elevation_offset: -0.25,
                geometry: FootingGeometry::Point {
                    at: [0.0, 0.0],
                    rotation_z: 0.0,
                    depth: 0.6,
                },
            }),
        );

        m
    }

    #[test]
    fn full_v02_model_validates_and_serde_roundtrips() {
        let model = sample_full_v02_model();
        validate_model(&model).expect("full 25-entity v0.2.0 sample model must validate");

        let json = serde_json::to_string_pretty(&model).unwrap();
        let decoded: BimboModel = serde_json::from_str(&json).unwrap();
        assert_eq!(model, decoded);
    }

    #[test]
    fn arc_curve2_and_curve3_exact_geometry() {
        // Semicircle of radius 2.0: start (0,0), end (4,0), bulge +1.0 => length = 2*pi
        let semi = Curve2::Arc {
            start: [0.0, 0.0],
            end: [4.0, 0.0],
            bulge: 1.0,
        };
        assert!((semi.length() - 2.0 * PI).abs() < 1e-9);
        let mid = semi.point_at_distance(PI);
        assert!((mid[0] - 2.0).abs() < 1e-9);
        assert!((mid[1] + 2.0).abs() < 1e-9); // CCW passes below chord
        let bbox = semi.aabb2();
        assert!((bbox.min[1] + 2.0).abs() < 1e-9);
        assert!((bbox.max[1] - 0.0).abs() < 1e-9);

        // 3D semicircle in XZ plane, radius 2.0
        let arc3 = Curve3::Arc {
            start: [0.0, 0.0, 0.0],
            mid: [2.0, 0.0, 2.0],
            end: [4.0, 0.0, 0.0],
        };
        assert!((arc3.length() - 2.0 * PI).abs() < 1e-9);
        assert!(arc3.sample_polyline(0.01).len() >= 8);
    }

    #[test]
    fn profile2_section_areas_and_polygons() {
        let rect = Profile2::Rect {
            width: 0.4,
            height: 0.5,
        };
        assert!((rect.section_area() - 0.2).abs() < 1e-9);
        let pipe = Profile2::Pipe {
            outer_diameter: 0.2,
            wall_thickness: 0.01,
        };
        let expected_pipe = PI * (0.1_f64.powi(2) - 0.09_f64.powi(2));
        assert!((pipe.section_area() - expected_pipe).abs() < 1e-9);
        let poly = pipe.to_polygon(16);
        assert_eq!(poly.outer.len(), 16);
        assert_eq!(poly.holes.len(), 1);
    }

    #[test]
    fn section_frame_and_vertical_span_resolution() {
        let mut model = sample_full_v02_model();
        // Rotate section by +90 deg at (10, 0, 1)
        add(
            &mut model,
            Entity::Section(SectionEntity {
                id: "sect:1".into(),
                name: "Section 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2 {
                    position: [10.0, 0.0, 1.0],
                    rotation_z: FRAC_PI_2,
                },
                section_code: Some("S-1".into()),
            }),
        );
        validate_model(&model).unwrap();
        let idx = ModelIndex::build(&model);
        let wp = idx.world_placement_of_storey("storey:2").unwrap();
        assert!((wp.position[2] - 4.0).abs() < 1e-9);
        assert!((wp.rotation_z - FRAC_PI_2).abs() < 1e-9);

        let wall = idx.get("wall:1").unwrap();
        assert!((idx.resolve_entity_height(wall).unwrap() - 2.75).abs() < 1e-9);
        assert_eq!(idx.spans_bound_to("storey:2").len(), 2); // wall:1 + col:1
        assert_eq!(idx.shafts_intersecting_storey("storey:1").len(), 1);
    }

    #[test]
    fn lowering_top_storey_rejects_overflowing_opening() {
        let mut model = sample_full_v02_model();
        // Lower storey:2 to 2.0 => wall:1 resolved height becomes 1.75 < door height 2.1
        add(
            &mut model,
            Entity::Storey(StoreyEntity {
                id: "storey:2".into(),
                name: "Level 2".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                elevation: 2.0,
                height: 3.0,
                kind: StoreyKind::Typical,
            }),
        );
        let errs = validate_model(&model).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.code == ValidationErrorCode::OpeningOutOfBounds
                && e.entity_id.as_deref() == Some("open:door1")));
    }

    #[test]
    fn validate_t1_error_codes() {
        // 1. Assembly usage mismatch (slab assembly on wall)
        let mut m = sample_full_v02_model();
        let Entity::Wall(mut w) = m.entities["wall:1"].as_ref().clone() else {
            panic!();
        };
        w.type_id = "asm:slab250".into();
        add(&mut m, Entity::Wall(w));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::InvalidAssemblyUsage));

        // 2. Profile usage mismatch (railing profile on column)
        let mut m = sample_full_v02_model();
        let Entity::Column(mut c) = m.entities["col:1"].as_ref().clone() else {
            panic!();
        };
        c.type_id = "prof:rail".into();
        add(&mut m, Entity::Column(c));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::InvalidProfileUsage));

        // 3. Self-storey span
        let mut m = sample_full_v02_model();
        let Entity::Column(mut c) = m.entities["col:1"].as_ref().clone() else {
            panic!();
        };
        c.span = VerticalSpan::ToStorey {
            top_storey_id: "storey:1".into(),
            top_offset: 3.0,
        };
        add(&mut m, Entity::Column(c));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::SpanSelfStorey));

        // 4. Shaft inverted range
        let mut m = sample_full_v02_model();
        let Entity::Shaft(mut s) = m.entities["shaft:1"].as_ref().clone() else {
            panic!();
        };
        s.top_storey_id = "storey:1".into();
        s.top_offset = -1.0;
        add(&mut m, Entity::Shaft(s));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::ShaftInvertedRange));

        // 5. Invalid setback on Member
        let mut m = sample_full_v02_model();
        let Entity::Member(mut mem) = m.entities["mem:1"].as_ref().clone() else {
            panic!();
        };
        mem.start_setback = 4.0;
        mem.end_setback = 3.0;
        add(&mut m, Entity::Member(mem));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::InvalidSetback));

        // 6. Roof invalid edgeIndex
        let mut m = sample_full_v02_model();
        let Entity::Roof(mut r) = m.entities["roof:1"].as_ref().clone() else {
            panic!();
        };
        if let RoofForm::Footprint {
            ref mut edge_overrides,
            ..
        } = r.form
        {
            edge_overrides[0].edge_index = 99;
        }
        add(&mut m, Entity::Roof(r));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::InvalidRoofEdgeIndex));

        // 7. Zone duplicate ref
        let mut m = sample_full_v02_model();
        let Entity::Zone(mut z) = m.entities["zone:apt1"].as_ref().clone() else {
            panic!();
        };
        z.space_ids.push("space:1".into());
        add(&mut m, Entity::Zone(z));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::DuplicateRefInList));

        // 8. Opening placement mismatch (Planar on Wall)
        let mut m = sample_full_v02_model();
        let Entity::Opening(mut o) = m.entities["open:door1"].as_ref().clone() else {
            panic!();
        };
        o.placement = OpeningPlacement::Planar {
            geometry: rect_region(1.0, 1.0, 2.0, 2.0),
        };
        add(&mut m, Entity::Opening(o));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::OpeningPlacementMismatch));

        // 9. Opening kind mismatch vs OpeningType
        let mut m = sample_full_v02_model();
        let Entity::Opening(mut o) = m.entities["open:door1"].as_ref().clone() else {
            panic!();
        };
        o.kind = OpeningKind::Window;
        add(&mut m, Entity::Opening(o));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::OpeningKindMismatch));

        // 10. Planar opening out of slab bounds
        let mut m = sample_full_v02_model();
        let Entity::Opening(mut o) = m.entities["open:hatch1"].as_ref().clone() else {
            panic!();
        };
        o.placement = OpeningPlacement::Planar {
            geometry: rect_region(9.0, 1.0, 12.0, 2.0),
        };
        add(&mut m, Entity::Opening(o));
        assert!(validate_model(&m)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::OpeningOutOfBounds));
    }

    #[test]
    fn migrate_v01_to_v02_lossless_upgrade() {
        let v01 = json!({
            "format": "bimbo",
            "version": "0.1.0",
            "revision": 3,
            "roots": ["site:main"],
            "entities": {
                "site:main": {
                    "id": "site:main",
                    "type": "Site",
                    "name": "Main Site",
                    "parent": null,
                    "world": null,
                    "boundary": { "outer": [[0.0,0.0],[20.0,0.0],[20.0,20.0],[0.0,20.0]] }
                },
                "mat:c": {
                    "id": "mat:c",
                    "type": "Material",
                    "name": "Concrete",
                    "parent": "site:main",
                    "category": "concrete",
                    "color": "#BFBFBF",
                    "opacity": 1.0,
                    "densityKgM3": 2400.0
                },
                "wtype:1": {
                    "id": "wtype:1",
                    "type": "WallType",
                    "name": "W200",
                    "parent": "site:main",
                    "layers": [{ "materialId": "mat:c", "thickness": 0.2, "role": "structure" }]
                },
                "stype:1": {
                    "id": "stype:1",
                    "type": "SlabType",
                    "name": "S250",
                    "parent": "site:main",
                    "layers": [{ "materialId": "mat:c", "thickness": 0.25, "role": "structure" }]
                },
                "bldg:1": {
                    "id": "bldg:1",
                    "type": "Building",
                    "name": "House",
                    "parent": "site:main",
                    "placement": { "position": [0.0,0.0,0.0], "rotationZ": 0.0 }
                },
                "grid:a": {
                    "id": "grid:a",
                    "type": "GridAxis",
                    "name": "A",
                    "parent": "bldg:1",
                    "start": [0.0,0.0],
                    "end": [0.0,10.0]
                },
                "storey:1": {
                    "id": "storey:1",
                    "type": "Storey",
                    "name": "L1",
                    "parent": "bldg:1",
                    "elevation": 0.0,
                    "height": 3.0
                },
                "wall:1": {
                    "id": "wall:1",
                    "type": "Wall",
                    "name": "W1",
                    "parent": "storey:1",
                    "typeId": "wtype:1",
                    "start": [0.0,0.0],
                    "end": [6.0,0.0],
                    "baseOffset": 0.0,
                    "height": 3.0,
                    "alignment": "center"
                },
                "open:1": {
                    "id": "open:1",
                    "type": "Opening",
                    "name": "D1",
                    "parent": "wall:1",
                    "kind": "door",
                    "offsetAlongAxis": 1.0,
                    "sillHeight": 0.0,
                    "width": 0.9,
                    "height": 2.1
                },
                "slab:1": {
                    "id": "slab:1",
                    "type": "Slab",
                    "name": "Floor 1",
                    "parent": "storey:1",
                    "typeId": "stype:1",
                    "kind": "floor",
                    "geometry": { "outer": [[0.0,0.0],[6.0,0.0],[6.0,5.0],[0.0,5.0]] },
                    "elevationOffset": 0.0
                },
                "space:1": {
                    "id": "space:1",
                    "type": "Space",
                    "name": "Room 1",
                    "parent": "storey:1",
                    "function": "living",
                    "geometry": { "outer": [[0.2,0.2],[5.8,0.2],[5.8,4.8],[0.2,4.8]] },
                    "baseOffset": 0.0,
                    "height": 2.75
                }
            }
        });

        let migrated = migrate_v01_to_v02(v01).expect("v0.1.0 should migrate cleanly");
        assert_eq!(migrated.version, BIMBO_VERSION);
        assert_eq!(migrated.revision, 3);
        assert_eq!(migrated.entities.len(), 11);
        assert_eq!(
            migrated.entities["wtype:1"].entity_type(),
            EntityType::AssemblyType
        );
        assert_eq!(
            migrated.entities["stype:1"].entity_type(),
            EntityType::AssemblyType
        );
    }

    #[test]
    fn patch_and_json_schema_exports_work() {
        let before = sample_full_v02_model();
        let mut target = before.clone();
        target.entities.remove("open:hatch1");
        let patch = diff_models_as_patch(&before, &target, "req-1".into()).unwrap();
        let inverse = compute_inverse_patch(&before, &patch, "inv-1".into(), 1);
        let after = apply_patch(&before, &patch).unwrap();
        let restored = apply_patch(&after, &inverse).unwrap();
        assert_eq!(before.entities, restored.entities);

        let schema = model_json_schema();
        assert!(schema.is_object());
        let entity_schema = entity_json_schema();
        assert!(serde_json::to_string(&entity_schema)
            .unwrap()
            .contains("CurtainWall"));
        let _ = BTreeMap::<String, String>::new();
    }

    #[test]
    fn family_type_and_instance_hosting_connectors_and_validation() {
        let mut m = sample_full_v02_model();
        let sha = "a".repeat(64);
        add(
            &mut m,
            Entity::FamilyType(FamilyTypeEntity {
                id: "fam:pump1".into(),
                name: "Pump P1".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::PlumbingEquipment,
                hosting: HostingMode::Free,
                shape: ShapeAsset::MeshRef {
                    sha256: sha.clone(),
                    format: MeshFormat::Glb,
                    bbox_min: [-0.3, -0.3, 0.0],
                    bbox_max: [0.3, 0.3, 0.8],
                },
                connectors: vec![ConnectorDef {
                    id: "inlet".into(),
                    position: [0.0, -0.3, 0.4],
                    direction: [0.0, -1.0, 0.0],
                    domain: MepDomain::ColdWater,
                    flow: FlowDirection::In,
                    profile: Profile2::Pipe {
                        outer_diameter: 0.05,
                        wall_thickness: 0.004,
                    },
                    rated_specs: Some(ConnectorSpecs::Fluid {
                        design_flow_m3s: Some(0.002),
                        nominal_pressure_pa: Some(250_000.0),
                    }),
                }],
                allow_scale_override: false,
                ifc_class_hint: Some("IfcPump".into()),
            }),
        );
        add(
            &mut m,
            Entity::FamilyType(FamilyTypeEntity {
                id: "fam:outlet1".into(),
                name: "Wall Outlet".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::Outlet,
                hosting: HostingMode::WallFace,
                shape: ShapeAsset::Primitives {
                    items: vec![SolidPrim::Box {
                        min: [-0.04, -0.02, -0.04],
                        max: [0.04, 0.02, 0.04],
                        material_id: Some("mat:steel".into()),
                    }],
                },
                connectors: vec![ConnectorDef {
                    id: "pwr".into(),
                    position: [0.0, 0.0, 0.0],
                    direction: [0.0, 1.0, 0.0],
                    domain: MepDomain::Power,
                    flow: FlowDirection::In,
                    profile: Profile2::Circle { radius: 0.01 },
                    rated_specs: Some(ConnectorSpecs::Electrical {
                        voltage_v: 230.0,
                        phases: 1,
                        poles: 2,
                        load_va: 1500.0,
                        power_factor: 0.95,
                    }),
                }],
                allow_scale_override: false,
                ifc_class_hint: None,
            }),
        );
        add(
            &mut m,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "inst:pump1".into(),
                name: "Main Pump".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "fam:pump1".into(),
                placement: HostPlacement::Free {
                    placement: Placement3 {
                        position: [2.0, 2.0, 0.0],
                        rotation: quat_identity(),
                    },
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            }),
        );
        add(
            &mut m,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "inst:outlet1".into(),
                name: "Outlet 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "fam:outlet1".into(),
                placement: HostPlacement::WallFace {
                    wall_id: "wall:1".into(),
                    offset_along_curve: 1.0,
                    elevation_from_base: 0.3,
                    side: WallSide::Left,
                    rotation_in_plane: 0.0,
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            }),
        );

        validate_model(&m).expect("v0.3.0 model with families must validate");
        let idx = ModelIndex::build(&m);
        let (pos, dir) = idx
            .world_connector_of_instance("inst:pump1", "inlet")
            .unwrap();
        // Section 1 is at x=+10, pump at local (2, 2, 0), connector at (0, -0.3, 0.4)
        assert!((pos[0] - 12.0).abs() < 1e-9);
        assert!((pos[1] - 1.7).abs() < 1e-9);
        assert!((dir[1] + 1.0).abs() < 1e-9);
        assert_eq!(idx.instances_hosted_on("wall:1").len(), 1);
        assert!(idx.world_aabb("inst:pump1").is_some());

        // Scale override forbidden
        let mut bad = m.clone();
        let Entity::FamilyInstance(mut fi) = bad.entities["inst:pump1"].as_ref().clone() else {
            panic!();
        };
        fi.scale = Some([1.5, 1.5, 1.5]);
        add(&mut bad, Entity::FamilyInstance(fi));
        assert!(validate_model(&bad)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::ScaleOverrideForbidden));

        // Bad quaternion
        let mut bad_q = m.clone();
        let Entity::FamilyInstance(mut fi) = bad_q.entities["inst:pump1"].as_ref().clone() else {
            panic!();
        };
        fi.placement = HostPlacement::Free {
            placement: Placement3 {
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 2.0],
            },
        };
        add(&mut bad_q, Entity::FamilyInstance(fi));
        assert!(validate_model(&bad_q)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::InvalidQuaternion));
    }

    #[test]
    fn mep_graph_inline_hosting_and_validation() {
        let mut m = sample_full_v02_model();
        add(
            &mut m,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:pipe50".into(),
                name: "DN50 Pipe".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Pipe,
                profile: Profile2::Pipe {
                    outer_diameter: 0.05,
                    wall_thickness: 0.004,
                },
                material_id: "mat:steel".into(),
                roughness_m: Some(0.0001),
                insulation_material_id: None,
            }),
        );
        add(
            &mut m,
            Entity::FamilyType(FamilyTypeEntity {
                id: "fam:valve50".into(),
                name: "Valve DN50".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::Valve,
                hosting: HostingMode::Inline,
                shape: ShapeAsset::Primitives {
                    items: vec![SolidPrim::Box {
                        min: [-0.08, -0.05, -0.05],
                        max: [0.08, 0.05, 0.05],
                        material_id: Some("mat:steel".into()),
                    }],
                },
                connectors: vec![ConnectorDef {
                    id: "in".into(),
                    position: [-0.08, 0.0, 0.0],
                    direction: [-1.0, 0.0, 0.0],
                    domain: MepDomain::ColdWater,
                    flow: FlowDirection::In,
                    profile: Profile2::Pipe {
                        outer_diameter: 0.05,
                        wall_thickness: 0.004,
                    },
                    rated_specs: None,
                }],
                allow_scale_override: false,
                ifc_class_hint: None,
            }),
        );
        add(
            &mut m,
            Entity::MepSystem(MepSystemEntity {
                id: "sys:cw1".into(),
                name: "Cold Water 1".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                domain: MepDomain::ColdWater,
                color: "#1E88E5".into(),
                source_instance_id: None,
                specs: Some(MepSystemSpecs::Fluid {
                    medium: "Water".into(),
                    design_temp_c: Some(15.0),
                    design_pressure_pa: Some(300_000.0),
                    min_slope: None,
                }),
            }),
        );
        add(
            &mut m,
            Entity::MepNode(MepNodeEntity {
                id: "mnode:1".into(),
                name: "Riser Base".into(),
                parent: Some("sys:cw1".into()),
                meta: EntityMeta::default(),
                position: [1.0, 1.0, 0.5],
                kind: MepNodeKind::RiserAnchor,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            }),
        );
        add(
            &mut m,
            Entity::MepNode(MepNodeEntity {
                id: "mnode:2".into(),
                name: "Run End".into(),
                parent: Some("sys:cw1".into()),
                meta: EntityMeta::default(),
                position: [5.0, 1.0, 0.5],
                kind: MepNodeKind::Cap,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            }),
        );
        add(
            &mut m,
            Entity::MepSegment(MepSegmentEntity {
                id: "mseg:1".into(),
                name: "Pipe Run 1".into(),
                parent: Some("sys:cw1".into()),
                meta: EntityMeta::default(),
                kind: MepSegmentKind::Pipe,
                type_id: "prof:pipe50".into(),
                start_node_id: "mnode:1".into(),
                end_node_id: "mnode:2".into(),
                mid_point: None,
                roll_rad: 0.0,
                insulation_thickness: Some(0.015),
                hosted_in_carrier_id: None,
            }),
        );
        add(
            &mut m,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "inst:valve1".into(),
                name: "Shutoff Valve".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "fam:valve50".into(),
                placement: HostPlacement::Inline {
                    segment_id: "mseg:1".into(),
                    param_t: 0.5,
                    roll_rad: 0.0,
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            }),
        );

        validate_model(&m).expect("v0.4.0 MEP model must validate");
        let idx = ModelIndex::build(&m);
        assert_eq!(idx.nodes_of_system("sys:cw1").len(), 2);
        assert_eq!(idx.segments_of_system("sys:cw1").len(), 1);
        assert_eq!(idx.incident_segments("mnode:1").len(), 1);
        assert_eq!(idx.instances_hosted_on("mseg:1").len(), 1);
        let vp = idx
            .world_placement_of_family_instance("inst:valve1")
            .unwrap();
        // Section 1 at x=+10, segment midpoint at x=3 => world x=13
        assert!((vp.position[0] - 13.0).abs() < 1e-9);
        assert!(idx.world_aabb("mseg:1").is_some());

        // Self-loop segment rejected
        let mut bad = m.clone();
        let Entity::MepSegment(mut s) = bad.entities["mseg:1"].as_ref().clone() else {
            panic!();
        };
        s.end_node_id = "mnode:1".into();
        add(&mut bad, Entity::MepSegment(s));
        assert!(validate_model(&bad)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::MepSelfLoopSegment));
    }

    #[test]
    fn t4_all_38_entities_phases_groups_terrain_mass_rebar_and_links() {
        let mut m = sample_full_v02_model();

        // Phases
        add(
            &mut m,
            Entity::Phase(PhaseEntity {
                id: "phase:existing".into(),
                name: "Existing".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                order: 0,
                kind: PhaseKind::Existing,
            }),
        );
        add(
            &mut m,
            Entity::Phase(PhaseEntity {
                id: "phase:new".into(),
                name: "New Construction".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                order: 1,
                kind: PhaseKind::NewConstruction,
            }),
        );

        // Covering
        add(
            &mut m,
            Entity::Covering(CoveringEntity {
                id: "cov:screed1".into(),
                name: "Floor Screed".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    phase: Some(PhaseSpan {
                        created_phase_id: "phase:new".into(),
                        demolished_phase_id: None,
                    }),
                    ..EntityMeta::default()
                },
                type_id: "asm:glazing".into(),
                kind: CoveringKind::Screed,
                host_id: Some("slab:1".into()),
                surface: CoveringSurface::Horizontal {
                    geometry: rect_region(0.2, 0.2, 5.8, 4.8),
                    elevation_offset: 0.0,
                    extrude_up: true,
                },
            }),
        );

        // Reinforcement on slab:1
        add(
            &mut m,
            Entity::Reinforcement(ReinforcementEntity {
                id: "rebar:mesh1".into(),
                name: "Slab Top Mesh".into(),
                parent: Some("slab:1".into()),
                meta: EntityMeta::default(),
                material_id: "mat:steel".into(),
                diameter: 0.012,
                grade: "A500C".into(),
                spec: RebarSpec::MeshSheet {
                    geometry: rect_region(0.1, 0.1, 9.9, 7.9),
                    elevation_z: -0.05,
                    step_x: 0.2,
                    step_y: 0.2,
                    diameter_y: Some(0.012),
                },
            }),
        );
        add(
            &mut m,
            Entity::Reinforcement(ReinforcementEntity {
                id: "rebar:bars1".into(),
                name: "Beam Main Bars".into(),
                parent: Some("mem:1".into()),
                meta: EntityMeta::default(),
                material_id: "mat:steel".into(),
                diameter: 0.016,
                grade: "A500C".into(),
                spec: RebarSpec::BarSet {
                    path: vec![Curve3::Line {
                        start: [0.2, 0.0, 2.6],
                        end: [5.8, 0.0, 2.6],
                    }],
                    bend_radius: 0.04,
                    distribution: Some(LinearArray {
                        direction: [0.0, 1.0, 0.0],
                        spacing: 0.06,
                        count: 3,
                    }),
                },
            }),
        );

        // Group
        add(
            &mut m,
            Entity::Group(GroupEntity {
                id: "grp:apt1".into(),
                name: "Typical Apt 1".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                kind: GroupKind::TypicalApartment,
                member_ids: vec!["wall:1".into(), "space:1".into()],
                template_key: Some("apt-1br".into()),
            }),
        );

        // Terrain & SiteElement
        add(
            &mut m,
            Entity::Terrain(TerrainEntity {
                id: "terr:main".into(),
                name: "Site Ground".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                type_id: None,
                surface: HeightField {
                    boundary: rect_region(-20.0, -20.0, 40.0, 40.0),
                    points: vec![[0.0, 0.0, 0.0], [20.0, 0.0, 0.5], [0.0, 20.0, -0.3]],
                    breaklines: vec![[[-10.0, 0.0, 0.0], [30.0, 0.0, 0.5]]],
                },
                base_thickness: 2.0,
                excavations: vec![Excavation {
                    geometry: rect_region(9.0, -1.0, 21.0, 9.0),
                    bottom_elevation: -1.5,
                }],
            }),
        );
        add(
            &mut m,
            Entity::SiteElement(SiteElementEntity {
                id: "selem:road1".into(),
                name: "Access Road".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                kind: SiteElementKind::Road,
                type_id: None,
                geometry: SiteGeometry::Corridor {
                    path: vec![Curve2::line([-15.0, -8.0], [30.0, -8.0])],
                    width: 6.0,
                },
                elevation_offset: 0.05,
                drape_on_terrain: true,
            }),
        );

        // Mass (lofted)
        add(
            &mut m,
            Entity::Mass(MassEntity {
                id: "mass:tower1".into(),
                name: "Concept Mass".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                operation: MassOperation::Solid,
                usage: MassUsage::Residential,
                form: MassForm::Lofted {
                    base: Polygon2 {
                        outer: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]],
                        holes: Vec::new(),
                    },
                    top: Polygon2 {
                        outer: vec![[1.0, 1.0], [9.0, 1.0], [9.0, 7.0], [1.0, 7.0]],
                        holes: Vec::new(),
                    },
                    base_offset: 0.0,
                    height: 18.0,
                },
                nominal_depth: None,
            }),
        );

        // ModelLink
        add(
            &mut m,
            Entity::ModelLink(ModelLinkEntity {
                id: "link:mep".into(),
                name: "MEP Federation".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                uri: "mep-model.bimbo".into(),
                discipline: Discipline::Mep,
                placement: Placement3::default(),
                read_only: true,
                pinned_revision: Some(5),
            }),
        );

        validate_model(&m).expect("v0.5.0 full 38-entity model must validate");
        let idx = ModelIndex::build(&m);
        assert!(!idx.entity_visible_in_phase(idx.get("cov:screed1").unwrap(), "phase:existing"));
        assert!(idx.entity_visible_in_phase(idx.get("cov:screed1").unwrap(), "phase:new"));
        assert_eq!(idx.groups_containing("wall:1").len(), 1);
        assert!(idx.world_aabb("terr:main").is_some());
        assert!(idx.world_aabb("mass:tower1").is_some());
        assert!(idx.world_aabb("rebar:bars1").is_some());

        // Duplicate phase order rejected
        let mut bad_p = m.clone();
        add(
            &mut bad_p,
            Entity::Phase(PhaseEntity {
                id: "phase:dup".into(),
                name: "Dup".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                order: 1,
                kind: PhaseKind::Stage,
            }),
        );
        assert!(validate_model(&bad_p)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::DuplicatePhaseOrder));

        // Group cycle rejected
        let mut bad_g = m.clone();
        add(
            &mut bad_g,
            Entity::Group(GroupEntity {
                id: "grp:b".into(),
                name: "Group B".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                kind: GroupKind::Generic,
                member_ids: vec!["grp:apt1".into()],
                template_key: None,
            }),
        );
        let Entity::Group(mut g1) = bad_g.entities["grp:apt1"].as_ref().clone() else {
            panic!();
        };
        g1.member_ids.push("grp:b".into());
        add(&mut bad_g, Entity::Group(g1));
        assert!(validate_model(&bad_g)
            .unwrap_err()
            .iter()
            .any(|e| e.code == ValidationErrorCode::GroupCycle));
    }
}
