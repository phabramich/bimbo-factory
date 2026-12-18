//! Disposable one-way projection (`BIM -> RenderPlan`) producing 3D meshes and 2D SVG floorplans.

pub mod binary;
pub mod glb;
pub mod ifc;
pub mod mesh;
mod poly2d;
pub mod svg;
pub mod types;

pub use binary::{
    decode_render_plan_binary, decode_render_plan_binary_with_metadata, encode_render_plan_binary,
    encode_render_plan_binary_for_doc, encode_render_plan_binary_v2,
    encode_render_plan_binary_v2_for_doc, encode_render_plan_diff_binary_for_doc,
    encode_render_plan_diff_binary_v2_for_doc, DecodedRenderPlanBinary, RenderPlanBinaryMetadata,
    BMBP_VERSION, BMBP_VERSION_V2,
};
pub use glb::export_render_plan_to_glb;
pub use ifc::{export_ifc43_snapshot, export_model_to_ifc43};
pub use mesh::{build_render_plan, build_render_plan_partial};
pub use svg::render_storey_svg;
pub use types::{
    GeometryQuality, InstanceMeshRef, RenderError, RenderLine, RenderMesh, RenderPlan,
    RenderPlanError, RenderPlanOptions, RenderTemplate, RenderTemplateInstance, SvgOptions,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI};
    use std::sync::Arc;

    use bimbo_schema::{
        quat_from_z_angle, quat_identity, validate_model, AssemblyTypeEntity, AssemblyUsage,
        BimboModel, BuildingEntity, BuildingKind, ColumnEntity, ComponentCategory,
        CurtainOverrides, CurtainPanelOverride, CurtainPanelReplacement, CurtainWallEntity,
        CurtainWallTypeEntity, Curve2, Curve3, Entity, EntityMeta, EntityType,
        FamilyInstanceEntity, FamilyTypeEntity, FootingEntity, FootingGeometry, FootingKind,
        GridAxisEntity, GridLayoutRule, HostPlacement, HostingMode, JoinPolicy, LayerRole,
        MaterialCategory, MaterialEntity, MaterialLayer, MemberEntity, MemberRole, MeshFormat,
        OpeningEntity, OpeningKind, OpeningOperation, OpeningPlacement, OpeningTypeEntity,
        Placement2, Placement3, Polygon2, Profile2, ProfileTypeEntity, ProfileUsage, RailingEntity,
        RailingSource, RampEntity, RampPart, Region2, RoofEdgeOverride, RoofEntity, RoofFacet,
        RoofForm, SectionEntity, SectionJustify, ShaftEntity, ShapeAsset, SlabEntity, SlabKind,
        SlabSlope, SolidPrim, SpaceEntity, SpaceFunction, StairConstruction, StairEntity,
        StairPart, StairTypeEntity, StoreyEntity, StoreyKind, VerticalSpan, WallAlignment,
        WallEntity, WallSide,
    };

    use super::*;

    fn add_entity(model: &mut BimboModel, entity: Entity) {
        model
            .entities
            .insert(entity.id().to_owned(), Arc::new(entity));
    }

    fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: vec![],
        })
    }

    fn base_model() -> BimboModel {
        let mut model = BimboModel::empty_site("site:main", "Main Site");
        add_entity(
            &mut model,
            Entity::Material(MaterialEntity {
                id: "mat:concrete".into(),
                name: "Concrete".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#BFBFBF".into(),
                opacity: 1.0,
                density_kg_m3: Some(2400.0),
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::Material(MaterialEntity {
                id: "mat:steel".into(),
                name: "Steel".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Steel,
                color: "#607080".into(),
                opacity: 1.0,
                density_kg_m3: Some(7850.0),
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::Material(MaterialEntity {
                id: "mat:glass".into(),
                name: "Glass".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Glass,
                color: "#88CCEE".into(),
                opacity: 0.4,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "wtype:200".into(),
                name: "Concrete 200".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:concrete".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "stype:250".into(),
                name: "Slab 250".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Slab,
                layers: vec![MaterialLayer {
                    material_id: "mat:concrete".into(),
                    thickness: 0.25,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "rtype:300".into(),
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
        add_entity(
            &mut model,
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "ctype:glass".into(),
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
        add_entity(
            &mut model,
            Entity::Building(BuildingEntity {
                id: "bldg:1".into(),
                name: "Building 1".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
        );
        add_entity(
            &mut model,
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "Level 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
        );
        model
    }

    fn mesh_signed_volume(mesh: &RenderMesh) -> f64 {
        let mut sum = 0.0;
        for tri in mesh.indices.chunks_exact(3) {
            let v0 = mesh.positions[tri[0] as usize];
            let v1 = mesh.positions[tri[1] as usize];
            let v2 = mesh.positions[tri[2] as usize];
            let cross = [
                v1[1] * v2[2] - v1[2] * v2[1],
                v1[2] * v2[0] - v1[0] * v2[2],
                v1[0] * v2[1] - v1[1] * v2[0],
            ];
            sum += v0[0] * cross[0] + v0[1] * cross[1] + v0[2] * cross[2];
        }
        sum / 6.0
    }

    fn assert_mesh_integrity(mesh: &RenderMesh) {
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.indices.len() % 3, 0);
        for &idx in &mesh.indices {
            assert!(
                (idx as usize) < mesh.positions.len(),
                "index {idx} out of bounds for len {}",
                mesh.positions.len()
            );
        }
        for n in &mesh.normals {
            let mag = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((mag - 1.0).abs() < 1e-9, "non-unit normal: {n:?} (|{mag}|)");
        }
        for tri in mesh.indices.chunks_exact(3) {
            let p0 = mesh.positions[tri[0] as usize];
            let p1 = mesh.positions[tri[1] as usize];
            let p2 = mesh.positions[tri[2] as usize];
            let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let gn = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let n0 = mesh.normals[tri[0] as usize];
            let dot = gn[0] * n0[0] + gn[1] * n0[1] + gn[2] * n0[2];
            assert!(
                dot >= -1e-9,
                "triangle winding disagrees with normal: dot={dot}, gn={gn:?}, n={n0:?}"
            );
        }
    }

    #[test]
    fn wall_without_openings_is_exact_12_triangle_box() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "South Wall".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: Curve2::line([0.0, 0.0], [6.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));

        let plan = build_render_plan(&model, &RenderPlanOptions::default());
        assert_eq!(plan.meshes.len(), 1);
        let mesh = &plan.meshes[0];
        assert_eq!(mesh.entity_id, "wall:1");
        assert_eq!(mesh.entity_type, EntityType::Wall);
        assert_eq!(mesh.indices.len(), 36);
        assert_eq!(mesh.positions.len(), 24);
        assert_mesh_integrity(mesh);

        let vol = mesh_signed_volume(mesh);
        let expected_vol = 6.0 * 3.0 * 0.2;
        assert!(
            (vol - expected_vol).abs() < 1e-9,
            "vol={vol}, expected={expected_vol}"
        );
    }

    #[test]
    fn wall_with_door_and_window_has_exact_cutout_volume_and_zero_interior_triangles() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "Facade".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: Curve2::line([0.0, 0.0], [8.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:door".into(),
                name: "Entry Door".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 1.0,
                    sill_height: 0.0,
                    width: 1.0,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: false,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:win".into(),
                name: "Living Window".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Window,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 4.0,
                    sill_height: 0.9,
                    width: 2.0,
                    height: 1.5,
                },
                flip_facing: false,
                flip_hand: false,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:void".into(),
                name: "Pass-through".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Void,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 6.5,
                    sill_height: 0.0,
                    width: 1.0,
                    height: 2.0,
                },
                flip_facing: false,
                flip_hand: false,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));

        let plan = build_render_plan(&model, &RenderPlanOptions::default());
        assert_eq!(plan.meshes.len(), 3);

        let wall_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "wall:1")
            .unwrap();
        assert_mesh_integrity(wall_mesh);

        let expected_vol = (8.0 * 3.0 - 1.0 * 2.1 - 2.0 * 1.5 - 1.0 * 2.0) * 0.2;
        let vol = mesh_signed_volume(wall_mesh);
        assert!(
            (vol - expected_vol).abs() < 1e-9,
            "vol={vol}, expected={expected_vol}"
        );

        let no_open = build_render_plan(
            &model,
            &RenderPlanOptions {
                include_openings: false,
                ..RenderPlanOptions::default()
            },
        );
        assert_eq!(no_open.meshes.len(), 1);

        let issued = export_ifc43_snapshot(&model, None, false).unwrap();
        assert_eq!(issued.matches("=IFCRELVOIDSELEMENT(").count(), 3);
        assert_eq!(issued.matches("=IFCRELFILLSELEMENT(").count(), 2);
        assert!(issued.contains("'open:door',2.1,1.,.DOOR."));
        assert!(issued.contains("'open:win',1.5,2.,.WINDOW."));
        assert!(export_ifc43_snapshot(&model, Some("unknown"), false).is_err());

        for (id, order) in [("before", 0), ("after", 1)] {
            add_entity(
                &mut model,
                Entity::Phase(bimbo_schema::PhaseEntity {
                    id: id.into(),
                    name: id.into(),
                    order,
                    kind: bimbo_schema::PhaseKind::Stage,
                    parent: Some("site:main".into()),
                    meta: Default::default(),
                }),
            );
        }
        for id in ["open:door", "open:void"] {
            let Entity::Opening(op) = Arc::make_mut(model.entities.get_mut(id).unwrap()) else {
                panic!()
            };
            op.meta.phase = Some(bimbo_schema::PhaseSpan {
                created_phase_id: "after".into(),
                demolished_phase_id: None,
            });
        }
        validate_model(&model).unwrap();
        let before = export_ifc43_snapshot(&model, Some("before"), false).unwrap();
        assert!(!before.contains("Entry Door") && !before.contains("Pass-through"));
        assert_eq!(before.matches("=IFCRELVOIDSELEMENT(").count(), 1);
        let plan = build_render_plan(
            &model,
            &RenderPlanOptions {
                phase_id: Some("before".into()),
                ..Default::default()
            },
        );
        let wall = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "wall:1")
            .unwrap();
        assert!((mesh_signed_volume(wall) - (24.0 - 3.0) * 0.2).abs() < 1e-8);
    }

    #[test]
    fn curved_arc_wall_with_opening_matches_analytical_volume() {
        let mut model = base_model();
        // Semicircle of radius 5.0 -> length = 5 * pi
        let arc = Curve2::Arc {
            start: [0.0, 0.0],
            end: [10.0, 0.0],
            bulge: 1.0,
        };
        let arc_len = arc.length();
        assert!((arc_len - 5.0 * PI).abs() < 1e-6);

        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:arc".into(),
                name: "Curved Facade".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: arc,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:arc_win".into(),
                name: "Arc Window".into(),
                parent: Some("wall:arc".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Window,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 3.0,
                    sill_height: 0.9,
                    width: 2.0,
                    height: 1.5,
                },
                flip_facing: false,
                flip_hand: false,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));

        let plan = build_render_plan(&model, &RenderPlanOptions::default());
        let wall_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "wall:arc")
            .unwrap();
        assert_mesh_integrity(wall_mesh);

        // Analytical volume of concentric circular arc wall: L * H * t - win_w * win_h * t
        let expected_vol = (arc_len * 3.0 - 2.0 * 1.5) * 0.2;
        let vol = mesh_signed_volume(wall_mesh);
        let rel_err = (vol - expected_vol).abs() / expected_vol;
        assert!(
            rel_err < 0.01,
            "curved wall vol={vol}, expected={expected_vol}, rel_err={rel_err}"
        );
    }

    #[test]
    fn slab_sloped_with_shaft_and_planar_opening_has_exact_volume() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "Level 2".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 3.0,
                height: 3.0,
                kind: StoreyKind::Typical,
            }),
        );
        // 10x8 = 80 m2 slab with 2x3 = 6 m2 built-in hole, 1x1 = 1 m2 planar opening,
        // and 2x2 = 4 m2 intersecting shaft (overlapping edge slightly? No, strictly inside: net = 69 m2)
        add_entity(
            &mut model,
            Entity::Slab(SlabEntity {
                id: "slab:1".into(),
                name: "Sloped Floor".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "stype:250".into(),
                kind: SlabKind::Floor,
                geometry: Region2::Polygon(Polygon2 {
                    outer: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]],
                    holes: vec![vec![[2.0, 2.0], [2.0, 5.0], [4.0, 5.0], [4.0, 2.0]]],
                }),
                elevation_offset: 0.1,
                slope: Some(SlabSlope {
                    origin: [0.0, 0.0],
                    direction: [1.0, 0.0],
                    grade: 0.05,
                }),
                structural: true,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:hatch".into(),
                name: "Hatch".into(),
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
        add_entity(
            &mut model,
            Entity::Shaft(ShaftEntity {
                id: "shaft:1".into(),
                name: "Elevator".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                geometry: rect_region(6.0, 1.0, 8.0, 3.0),
                base_storey_id: "storey:1".into(),
                base_offset: -1.0,
                top_storey_id: "storey:1".into(),
                top_offset: 3.0,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));

        let plan = build_render_plan(&model, &RenderPlanOptions::default());
        assert_eq!(plan.meshes.len(), 1);
        let mesh = &plan.meshes[0];
        assert_mesh_integrity(mesh);

        // Net area = 80 - 6 - 1 - 4 = 69 m^2; thickness = 0.25 -> Vol = 17.25 m^3
        let expected_vol = 69.0 * 0.25;
        let vol = mesh_signed_volume(mesh);
        assert!(
            (vol - expected_vol).abs() < 1e-6,
            "vol={vol}, expected={expected_vol}"
        );

        let step = export_model_to_ifc43(&model, &plan).unwrap();
        assert_eq!(step.matches("=IFCOPENINGELEMENT(").count(), 2);
        assert_eq!(step.matches("=IFCRELVOIDSELEMENT(").count(), 2);

        // Edge-overlapping shaft triggers general BSP subtraction
        add_entity(
            &mut model,
            Entity::Shaft(ShaftEntity {
                id: "shaft:edge".into(),
                name: "Edge Shaft".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                geometry: rect_region(8.0, 6.0, 12.0, 9.0), // overlaps [8..10] x [6..8] = 4 m^2
                base_storey_id: "storey:1".into(),
                base_offset: -1.0,
                top_storey_id: "storey:1".into(),
                top_offset: 3.0,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));
        let plan2 = build_render_plan(&model, &RenderPlanOptions::default());
        let mesh2 = &plan2.meshes[0];
        assert_mesh_integrity(mesh2);
        let expected_vol2 = (69.0 - 4.0) * 0.25;
        let vol2 = mesh_signed_volume(mesh2);
        assert!(
            (vol2 - expected_vol2).abs() < 1e-6,
            "bsp vol={vol2}, expected={expected_vol2}"
        );
    }

    #[test]
    fn shaft_cutout_follows_slab_elevation_and_phase() {
        use bimbo_schema::{PhaseEntity, PhaseKind, PhaseSpan};
        let mut model = base_model();
        for (id, order) in [("before", 0), ("after", 1)] {
            add_entity(
                &mut model,
                Entity::Phase(PhaseEntity {
                    id: id.into(),
                    name: id.into(),
                    parent: Some("site:main".into()),
                    meta: Default::default(),
                    order,
                    kind: PhaseKind::Stage,
                }),
            );
        }
        for (id, elevation_offset) in [("lower", 0.0), ("upper", 1.0)] {
            add_entity(
                &mut model,
                Entity::Slab(SlabEntity {
                    id: id.into(),
                    name: id.into(),
                    parent: Some("storey:1".into()),
                    meta: Default::default(),
                    type_id: "stype:250".into(),
                    kind: SlabKind::Floor,
                    geometry: rect_region(0.0, 0.0, 10.0, 8.0),
                    elevation_offset,
                    slope: None,
                    structural: true,
                }),
            );
        }
        add_entity(
            &mut model,
            Entity::Shaft(ShaftEntity {
                id: "shaft".into(),
                name: "Shaft".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta {
                    phase: Some(PhaseSpan {
                        created_phase_id: "after".into(),
                        demolished_phase_id: None,
                    }),
                    ..Default::default()
                },
                geometry: rect_region(1.0, 1.0, 3.0, 3.0),
                base_storey_id: "storey:1".into(),
                top_storey_id: "storey:1".into(),
                base_offset: -0.5,
                top_offset: 0.2,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));
        for (phase, lower_area) in [("before", 80.0), ("after", 76.0)] {
            let step = export_ifc43_snapshot(&model, Some(phase), false).unwrap();
            assert_eq!(
                step.matches("=IFCOPENINGELEMENT(").count(),
                usize::from(phase == "after")
            );
            let plan = build_render_plan(
                &model,
                &RenderPlanOptions {
                    phase_id: Some(phase.into()),
                    ..Default::default()
                },
            );
            assert_eq!(plan.meshes.len(), 2);
            for mesh in &plan.meshes {
                let area = if mesh.entity_id == "lower" {
                    lower_area
                } else {
                    80.0
                };
                assert!((mesh_signed_volume(mesh) - area * 0.25).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn rotated_section_propagates_world_transform() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::Section(SectionEntity {
                id: "sect:1".into(),
                name: "Wing B".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2 {
                    position: [10.0, 20.0, 1.0],
                    rotation_z: FRAC_PI_2,
                },
                section_code: Some("WB".into()),
            }),
        );
        add_entity(
            &mut model,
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
        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "Local +X Wall".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: Curve2::line([0.0, 0.0], [4.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));

        let plan = build_render_plan(&model, &RenderPlanOptions::default());
        let mesh = &plan.meshes[0];
        assert_mesh_integrity(mesh);
        assert!((mesh.aabb.min[0] - 9.9).abs() < 1e-9);
        assert!((mesh.aabb.max[0] - 10.1).abs() < 1e-9);
        assert!((mesh.aabb.min[1] - 20.0).abs() < 1e-9);
        assert!((mesh.aabb.max[1] - 24.0).abs() < 1e-9);
        assert!((mesh.aabb.min[2] - 1.0).abs() < 1e-9);
        assert!((mesh.aabb.max[2] - 4.0).abs() < 1e-9);
    }

    #[test]
    fn kr_and_t1_ar_meshes_pass_integrity_and_volume_checks() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:ibeam".into(),
                name: "IPE 300".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::IShape {
                    width: 0.15,
                    height: 0.3,
                    web_thickness: 0.01,
                    flange_thickness: 0.02,
                    fillet_radius: None,
                },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:pad".into(),
                name: "Pad 1x1".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::Rect {
                    width: 1.0,
                    height: 1.0,
                },
                material_id: "mat:concrete".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:mull".into(),
                name: "Mullion".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Mullion,
                profile: Profile2::HollowRect {
                    width: 0.06,
                    height: 0.12,
                    wall_thickness: 0.005,
                },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:rail".into(),
                name: "Handrail".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Railing,
                profile: Profile2::Circle { radius: 0.025 },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::CurtainWallType(CurtainWallTypeEntity {
                id: "cwtype:1".into(),
                name: "CW".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                u_grid: GridLayoutRule::FixedDistance { spacing: 1.5 },
                v_grid: GridLayoutRule::FixedCount { count: 2 },
                mullion_profile_id: "prof:mull".into(),
                transom_profile_id: "prof:mull".into(),
                panel_assembly_id: "ctype:glass".into(),
            }),
        );
        add_entity(
            &mut model,
            Entity::StairType(StairTypeEntity {
                id: "sttype:1".into(),
                name: "Mono".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                construction: StairConstruction::Monolithic,
                min_tread: 0.28,
                max_riser: 0.18,
                waist_thickness: 0.2,
                material_id: "mat:concrete".into(),
                default_railing_profile_id: Some("prof:rail".into()),
            }),
        );

        // I-beam Member (length 6.0 - 0.2 - 0.2 = 5.6 m)
        let ibeam_profile = Profile2::IShape {
            width: 0.15,
            height: 0.3,
            web_thickness: 0.01,
            flange_thickness: 0.02,
            fillet_radius: None,
        };
        add_entity(
            &mut model,
            Entity::Member(MemberEntity {
                id: "mem:ibeam".into(),
                name: "Beam B1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:ibeam".into(),
                role: MemberRole::Beam,
                curve: Curve3::line([0.0, 0.0, 2.75], [6.0, 0.0, 2.75]),
                roll_rad: 0.0,
                justify: SectionJustify::Top,
                start_setback: 0.2,
                end_setback: 0.2,
                join_policy: JoinPolicy::Auto,
            }),
        );

        // Curved 3D Member
        add_entity(
            &mut model,
            Entity::Member(MemberEntity {
                id: "mem:arch".into(),
                name: "Arch Rib".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:ibeam".into(),
                role: MemberRole::Girder,
                curve: Curve3::Arc {
                    start: [0.0, 10.0, 0.0],
                    mid: [2.0, 10.0, 2.0],
                    end: [4.0, 10.0, 0.0],
                },
                roll_rad: 0.0,
                justify: SectionJustify::Center,
                start_setback: 0.0,
                end_setback: 0.0,
                join_policy: JoinPolicy::Auto,
            }),
        );

        // Slanted Column
        add_entity(
            &mut model,
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "Col 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("K-1".into()),
                    ..EntityMeta::default()
                },
                type_id: "prof:pad".into(),
                base: [0.0, 0.0],
                top_delta: Some([0.2, 0.0]),
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
            }),
        );

        // Pad Footing (1.0 x 1.0 x 0.6 = 0.6 m^3) & Strip Footing (4.0 x 1.0 x 0.5 = 2.0 m^3)
        add_entity(
            &mut model,
            Entity::Footing(FootingEntity {
                id: "foot:pad".into(),
                name: "Pad F1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                kind: FootingKind::Pad,
                type_id: "prof:pad".into(),
                elevation_offset: 0.0,
                geometry: FootingGeometry::Point {
                    at: [0.0, 0.0],
                    rotation_z: 0.0,
                    depth: 0.6,
                },
            }),
        );
        add_entity(
            &mut model,
            Entity::Footing(FootingEntity {
                id: "foot:strip".into(),
                name: "Strip F2".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                kind: FootingKind::Strip,
                type_id: "prof:pad".into(),
                elevation_offset: 0.0,
                geometry: FootingGeometry::Strip {
                    curve: Curve2::line([0.0, -5.0], [4.0, -5.0]),
                    depth: 0.5,
                },
            }),
        );

        // Straight Stair (len 4.0, width 1.0, 10 risers, height 2.0, waist 0.2)
        // Analytical volume = (4.0 * 0.2 + 10 * 0.5 * 0.4 * 0.2) * 1.0 = 1.2 m^3
        add_entity(
            &mut model,
            Entity::Stair(StairEntity {
                id: "stair:1".into(),
                name: "Main Stair".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "sttype:1".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 2.0 },
                parts: vec![StairPart::Flight {
                    path: Curve2::line([2.0, 2.0], [6.0, 2.0]),
                    width: 1.0,
                    riser_count: 10,
                    start_z: 0.0,
                    end_z: 2.0,
                }],
            }),
        );

        // Ramp + Hosted Railing
        add_entity(
            &mut model,
            Entity::Ramp(RampEntity {
                id: "ramp:1".into(),
                name: "Ramp 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "stype:250".into(),
                base_offset: 0.0,
                parts: vec![RampPart::Run {
                    path: Curve2::line([0.0, -2.0], [5.0, -2.0]),
                    width: 1.2,
                    start_z: 0.0,
                    end_z: 0.5,
                }],
                max_allowed_slope: Some(0.1),
            }),
        );
        add_entity(
            &mut model,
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

        // Curtain Wall
        add_entity(
            &mut model,
            Entity::CurtainWall(CurtainWallEntity {
                id: "cw:1".into(),
                name: "East CW".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "cwtype:1".into(),
                curve: Curve2::line([10.0, 0.0], [10.0, 4.5]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                overrides: CurtainOverrides {
                    panel_overrides: vec![CurtainPanelOverride {
                        u_index: 1,
                        v_index: 0,
                        replacement: CurtainPanelReplacement::Empty,
                    }],
                    ..Default::default()
                },
            }),
        );

        // Footprint Roof (10x8 with 0.5m overhang, 1 gable edge) & Facet Roof
        add_entity(
            &mut model,
            Entity::Roof(RoofEntity {
                id: "roof:foot".into(),
                name: "Pitched Roof".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "rtype:300".into(),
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
        add_entity(
            &mut model,
            Entity::Roof(RoofEntity {
                id: "roof:facet".into(),
                name: "Facet Roof".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "rtype:300".into(),
                elevation_offset: 3.0,
                form: RoofForm::Facets {
                    planes: vec![RoofFacet {
                        vertices: vec![
                            [12.0, 0.0, 3.0],
                            [16.0, 0.0, 3.0],
                            [16.0, 4.0, 4.0],
                            [12.0, 4.0, 4.0],
                        ],
                    }],
                },
            }),
        );

        assert_eq!(validate_model(&model), Ok(()));
        let plan = build_render_plan(&model, &RenderPlanOptions::default());

        for mesh in &plan.meshes {
            assert_mesh_integrity(mesh);
        }

        // Exact volume checks
        let ibeam = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "mem:ibeam")
            .unwrap();
        let expected_ibeam_vol = ibeam_profile.section_area() * 5.6;
        assert!(
            (mesh_signed_volume(ibeam) - expected_ibeam_vol).abs() < 1e-6,
            "ibeam vol={}, expected={expected_ibeam_vol}",
            mesh_signed_volume(ibeam)
        );

        let pad = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "foot:pad")
            .unwrap();
        assert!((mesh_signed_volume(pad) - 0.6).abs() < 1e-6);

        let strip = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "foot:strip")
            .unwrap();
        assert!((mesh_signed_volume(strip) - 2.0).abs() < 1e-6);

        let stair = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "stair:1")
            .unwrap();
        assert!(
            (mesh_signed_volume(stair) - 1.2).abs() < 1e-6,
            "stair vol={}",
            mesh_signed_volume(stair)
        );

        let col = plan.meshes.iter().find(|m| m.entity_id == "col:1").unwrap();
        assert!((mesh_signed_volume(col) - 3.0).abs() < 1e-6);

        // Roof footprint area with 0.5m overhang on 10x8 => 11x9 = 99 m^2, thickness 0.3 => 29.7 m^3
        let roof = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "roof:foot")
            .unwrap();
        assert!(
            (mesh_signed_volume(roof) - 99.0 * 0.3).abs() < 1e-4,
            "roof vol={}",
            mesh_signed_volume(roof)
        );

        // Curtain wall produces 2 meshes (steel frame + glass panels)
        let cw_count = plan.meshes.iter().filter(|m| m.entity_id == "cw:1").count();
        assert_eq!(cw_count, 2);
    }

    #[test]
    fn spaces_grid_and_storey_filter_work() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::Storey(StoreyEntity {
                id: "storey:2".into(),
                name: "Level 2".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 3.0,
                height: 3.0,
                kind: StoreyKind::Typical,
            }),
        );
        add_entity(
            &mut model,
            Entity::GridAxis(GridAxisEntity {
                id: "grid:a".into(),
                name: "A".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                curve: Curve2::line([0.0, 0.0], [0.0, 10.0]),
            }),
        );
        add_entity(
            &mut model,
            Entity::Space(SpaceEntity {
                boundary_walls: Vec::new(),
                id: "space:1".into(),
                name: "Living".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                function: SpaceFunction::Living,
                number: None,
                geometry: rect_region(0.0, 0.0, 5.0, 4.0),
                base_offset: 0.0,
                height: 2.8,
                unheated: false,
            }),
        );
        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:2".into(),
                name: "Upper Wall".into(),
                parent: Some("storey:2".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: Curve2::line([0.0, 0.0], [5.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));

        let plan = build_render_plan(
            &model,
            &RenderPlanOptions {
                storey_ids: Some(vec!["storey:1".into()]),
                include_spaces: true,
                include_openings: true,
                include_grid: true,
                max_chord_err: 0.01,
                ..Default::default()
            },
        );
        assert_eq!(plan.meshes.len(), 1);
        assert_eq!(plan.meshes[0].entity_id, "space:1");
        assert_mesh_integrity(&plan.meshes[0]);
        assert!((mesh_signed_volume(&plan.meshes[0]) - 5.0 * 4.0 * 2.8).abs() < 1e-9);
        assert_eq!(plan.lines.len(), 1);
        assert_eq!(plan.lines[0].entity_id, "grid:a");
        assert!(plan.world_aabb.is_some());
    }

    #[test]
    fn render_storey_svg_v02_renders_curved_walls_flips_columns_shafts_stairs_and_marks() {
        let mut model = base_model();
        let empty_svg = render_storey_svg(&model, "storey:1", &SvgOptions::default()).unwrap();
        assert!(empty_svg.starts_with("<svg "));
        assert!(empty_svg.ends_with("</svg>"));
        assert!(!empty_svg.contains("NaN"));

        let err = render_storey_svg(&model, "storey:missing", &SvgOptions::default()).unwrap_err();
        assert!(matches!(err, RenderError::StoreyNotFound(_)));

        add_entity(
            &mut model,
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:col".into(),
                name: "Col 400".into(),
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
        add_entity(
            &mut model,
            Entity::StairType(StairTypeEntity {
                id: "sttype:1".into(),
                name: "Mono".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                construction: StairConstruction::Monolithic,
                min_tread: 0.28,
                max_riser: 0.18,
                waist_thickness: 0.18,
                material_id: "mat:concrete".into(),
                default_railing_profile_id: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "Floor <script>alert(1)</script> & 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
        );
        add_entity(
            &mut model,
            Entity::GridAxis(GridAxisEntity {
                id: "grid:arc".into(),
                name: "A".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                curve: Curve2::Arc {
                    start: [0.0, 0.0],
                    end: [0.0, 6.0],
                    bulge: 0.2,
                },
            }),
        );
        add_entity(
            &mut model,
            Entity::Slab(SlabEntity {
                id: "slab:1".into(),
                name: "Slab".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "stype:250".into(),
                kind: SlabKind::Floor,
                geometry: Region2::Polygon(Polygon2 {
                    outer: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]],
                    holes: vec![vec![[1.0, 1.0], [1.0, 2.0], [2.0, 2.0], [2.0, 1.0]]],
                }),
                elevation_offset: 0.0,
                slope: None,
                structural: true,
            }),
        );
        add_entity(
            &mut model,
            Entity::Shaft(ShaftEntity {
                id: "shaft:1".into(),
                name: "Lift".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta {
                    mark: Some("SH-1".into()),
                    ..EntityMeta::default()
                },
                geometry: rect_region(5.0, 4.0, 7.0, 5.5),
                base_storey_id: "storey:1".into(),
                base_offset: -0.5,
                top_storey_id: "storey:1".into(),
                top_offset: 3.0,
            }),
        );
        add_entity(
            &mut model,
            Entity::Space(SpaceEntity {
                boundary_walls: Vec::new(),
                id: "space:1".into(),
                name: "Room <A&B>".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                function: SpaceFunction::Living,
                number: Some("101".into()),
                geometry: rect_region(0.2, 0.2, 5.8, 3.8),
                base_offset: 0.0,
                height: 2.8,
                unheated: false,
            }),
        );
        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "South".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("W-01".into()),
                    ..EntityMeta::default()
                },
                type_id: "wtype:200".into(),
                curve: Curve2::Arc {
                    start: [0.0, 0.0],
                    end: [6.0, 0.0],
                    bulge: 0.2,
                },
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:1".into(),
                name: "Door".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta {
                    mark: Some("D-1".into()),
                    ..EntityMeta::default()
                },
                kind: OpeningKind::Door,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 1.0,
                    sill_height: 0.0,
                    width: 1.0,
                    height: 2.1,
                },
                flip_facing: true,
                flip_hand: true,
            }),
        );
        add_entity(
            &mut model,
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "Col".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("K-1".into()),
                    ..EntityMeta::default()
                },
                type_id: "prof:col".into(),
                base: [0.0, 0.0],
                top_delta: None,
                rotation_z: 0.0,
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                structural: true,
                room_bounding: true,
            }),
        );
        add_entity(
            &mut model,
            Entity::Stair(StairEntity {
                id: "stair:1".into(),
                name: "Stair".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "sttype:1".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                parts: vec![StairPart::Flight {
                    path: Curve2::line([3.0, 2.0], [6.5, 2.0]),
                    width: 1.2,
                    riser_count: 16,
                    start_z: 0.0,
                    end_z: 3.0,
                }],
            }),
        );

        let svg = render_storey_svg(&model, "storey:1", &SvgOptions::default()).unwrap();
        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(!svg.contains("<script>"));
        assert!(svg.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; 1"));
        assert!(svg.contains("Room &lt;A&amp;B&gt;"));
        // A single homogeneous layer has no internal interface to draw.
        let assembly = model.entities.get_mut("wtype:200").unwrap();
        if let Entity::AssemblyType(t) = std::sync::Arc::make_mut(assembly) {
            t.layers[0].thickness = 0.1;
            t.layers.push(t.layers[0].clone());
        }
        let detailed =
            crate::svg::render_working_plan(&model, "storey:1", &SvgOptions::default(), None)
                .unwrap();
        assert!(detailed.contains(r#"id="dimensions""#));
        assert!(detailed.contains(r#"data-layer="build-up""#));
        assert!(!svg.contains(r#"id="dimensions""#));
        assert!(svg.contains("fill-rule=\"evenodd\""));
        assert!(svg.contains("m²"));
        assert!(svg.contains(r#"id="columns""#));
        assert!(svg.contains(r#"id="shafts""#));
        assert!(svg.contains("W-01"));
        assert!(svg.contains("K-1"));
        assert!(svg.contains("SH-1"));
        assert!(svg.contains("D-1"));
        assert!(!svg.contains("NaN"));
    }

    #[test]
    fn family_primitives_meshref_wallface_and_opening_family_render_cleanly() {
        let mut model = base_model();
        let sha_door = "b".repeat(64);
        let sha_chair = "c".repeat(64);

        add_entity(
            &mut model,
            Entity::FamilyType(FamilyTypeEntity {
                id: "ft:box".into(),
                name: "Equipment Box".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::HvacEquipment,
                hosting: HostingMode::Free,
                shape: ShapeAsset::Primitives {
                    items: vec![
                        SolidPrim::Box {
                            min: [0.0, 0.0, 0.0],
                            max: [1.0, 2.0, 3.0],
                            material_id: Some("mat:steel".into()),
                        },
                        SolidPrim::Cylinder {
                            base: [0.5, 1.0, 3.0],
                            radius: 0.25,
                            height: 1.0,
                            axis: [0.0, 0.0, 1.0],
                            material_id: Some("mat:steel".into()),
                        },
                        SolidPrim::Sphere {
                            center: [0.5, 1.0, 4.5],
                            radius: 0.3,
                            material_id: Some("mat:glass".into()),
                        },
                    ],
                },
                connectors: Vec::new(),
                allow_scale_override: false,
                ifc_class_hint: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyType(FamilyTypeEntity {
                id: "ft:chair".into(),
                name: "Chair GLB".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::Furniture,
                hosting: HostingMode::Free,
                shape: ShapeAsset::MeshRef {
                    sha256: sha_chair.clone(),
                    format: MeshFormat::Glb,
                    bbox_min: [-0.3, -0.3, 0.0],
                    bbox_max: [0.3, 0.3, 0.9],
                },
                connectors: Vec::new(),
                allow_scale_override: true,
                ifc_class_hint: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyType(FamilyTypeEntity {
                id: "ft:sensor".into(),
                name: "Wall Sensor".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::Sensor,
                hosting: HostingMode::WallFace,
                shape: ShapeAsset::Primitives {
                    items: vec![SolidPrim::Box {
                        min: [-0.1, 0.0, -0.1],
                        max: [0.1, 0.05, 0.1],
                        material_id: Some("mat:steel".into()),
                    }],
                },
                connectors: Vec::new(),
                allow_scale_override: false,
                ifc_class_hint: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyType(FamilyTypeEntity {
                id: "ft:door_mesh".into(),
                name: "Door GLB".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::DoorAssembly,
                hosting: HostingMode::Opening,
                shape: ShapeAsset::MeshRef {
                    sha256: sha_door.clone(),
                    format: MeshFormat::Glb,
                    bbox_min: [-0.45, -0.05, 0.0],
                    bbox_max: [0.45, 0.05, 2.1],
                },
                connectors: Vec::new(),
                allow_scale_override: false,
                ifc_class_hint: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::OpeningType(OpeningTypeEntity {
                id: "ot:door".into(),
                name: "Door 900".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                default_width: 0.9,
                default_height: 2.1,
                default_sill: 0.0,
                operation: OpeningOperation::SingleSwing,
                frame_material_id: None,
                panel_material_id: None,
                family_type_id: Some("ft:door_mesh".into()),
                fire_rating: None,
                u_value_wm2k: None,
                acoustic_rw_db: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "Wall".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: Curve2::line([0.0, 0.0], [6.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        );
        add_entity(
            &mut model,
            Entity::Opening(OpeningEntity {
                id: "open:1".into(),
                name: "Door".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: Some("ot:door".into()),
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 2.0,
                    sill_height: 0.0,
                    width: 0.9,
                    height: 2.1,
                },
                flip_facing: true,
                flip_hand: true,
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "fi:box".into(),
                name: "AHU".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("EQ-1".into()),
                    ..EntityMeta::default()
                },
                type_id: "ft:box".into(),
                placement: HostPlacement::Free {
                    placement: Placement3 {
                        position: [3.0, 3.0, 0.0],
                        rotation: quat_identity(),
                    },
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "fi:chair".into(),
                name: "Chair".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("CH-1".into()),
                    ..EntityMeta::default()
                },
                type_id: "ft:chair".into(),
                placement: HostPlacement::Free {
                    placement: Placement3 {
                        position: [1.5, 2.0, 0.0],
                        rotation: quat_from_z_angle(FRAC_PI_2),
                    },
                },
                mirrored: false,
                material_override_id: Some("mat:glass".into()),
                scale: Some([1.0, 1.0, 1.0]),
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "fi:sensor".into(),
                name: "Wall Sensor 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("SN-1".into()),
                    ..EntityMeta::default()
                },
                type_id: "ft:sensor".into(),
                placement: HostPlacement::WallFace {
                    wall_id: "wall:1".into(),
                    offset_along_curve: 4.5,
                    elevation_from_base: 1.5,
                    side: WallSide::Left,
                    rotation_in_plane: 0.0,
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            }),
        );

        assert_eq!(validate_model(&model), Ok(()));
        let plan = build_render_plan(&model, &RenderPlanOptions::default());

        // SolidPrim meshes: fi:box + fi:sensor
        let box_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "fi:box" && m.material_id.as_deref() == Some("mat:steel"))
            .expect("fi:box mesh");
        assert_mesh_integrity(box_mesh);
        let glass = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "fi:box" && m.material_id.as_deref() == Some("mat:glass"))
            .expect("separate glass");
        assert_mesh_integrity(glass);
        assert!(glass.opacity < box_mesh.opacity);
        assert_eq!(
            plan.meshes
                .iter()
                .filter(|m| m.entity_id == "fi:box")
                .count(),
            2
        );
        assert!(mesh_signed_volume(box_mesh) > 6.0);
        assert_eq!(box_mesh.entity_type, EntityType::FamilyInstance);

        let sensor_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "fi:sensor")
            .expect("fi:sensor mesh");
        assert_mesh_integrity(sensor_mesh);
        assert!((mesh_signed_volume(sensor_mesh) - 0.2 * 0.2 * 0.05).abs() < 1e-6);
        assert!(sensor_mesh.aabb.min[0] > 4.35 && sensor_mesh.aabb.max[0] < 4.65);
        assert!(sensor_mesh.aabb.min[2] > 1.35 && sensor_mesh.aabb.max[2] < 1.65);

        // MeshRef instances: fi:chair + open:1 (door OpeningType -> familyTypeId)
        assert_eq!(plan.instances.len(), 2);
        let chair_inst = plan
            .instances
            .iter()
            .find(|i| i.entity_id == "fi:chair")
            .expect("chair instance");
        assert_eq!(chair_inst.sha256, sha_chair);
        assert_eq!(chair_inst.format, "glb");
        assert_eq!(
            chair_inst.material_override_color.as_deref(),
            Some("#88CCEE")
        );
        assert!((chair_inst.transform[12] - 1.5).abs() < 1e-6);
        assert!((chair_inst.transform[13] - 2.0).abs() < 1e-6);
        // A corner exported as (x,z,-y) on a chair rotated 90° in plan.
        let m = chair_inst.transform;
        let point = [0.3, 0.9, -0.3];
        let world: [f64; 3] = std::array::from_fn(|i| {
            m[i] * point[0] + m[4 + i] * point[1] + m[8 + i] * point[2] + m[12 + i]
        });
        assert!((world[0] - chair_inst.bbox.min[0]).abs() < 1e-6);
        assert!((world[1] - chair_inst.bbox.max[1]).abs() < 1e-6);
        assert!((world[2] - chair_inst.bbox.max[2]).abs() < 1e-6);

        let door_inst = plan
            .instances
            .iter()
            .find(|i| i.entity_id == "open:1")
            .expect("opening family instance ref");
        assert_eq!(door_inst.sha256, sha_door);
        assert!(door_inst.mirrored);
        // s_mid = 2.0 + 0.45 = 2.45; flip_facing rotates 180 deg -> transform[0] reflects flip_hand & 180° (+1.0)
        assert!((door_inst.transform[12] - 2.45).abs() < 1e-6);
        assert!((door_inst.transform[0] - 1.0).abs() < 1e-6);
        assert!(
            door_inst.transform[6] > 0.0,
            "mirrored door remains upright"
        );

        let detailed =
            crate::svg::render_working_plan(&model, "storey:1", &SvgOptions::default(), None)
                .unwrap();
        assert!(detailed.contains(r#"data-layer="furniture""#));
        // SVG includes family-instances layer & mark labels
        let svg = render_storey_svg(&model, "storey:1", &SvgOptions::default()).unwrap();
        assert!(svg.contains(r#"id="family-instances""#));
        assert!(svg.contains("EQ-1"));
        assert!(svg.contains("CH-1"));
        assert!(svg.contains("SN-1"));
        assert!(svg.contains(r#"stroke-dasharray="3,2""#));
        let door_type = model.entities.get_mut("ot:door").unwrap();
        if let Entity::OpeningType(t) = std::sync::Arc::make_mut(door_type) {
            t.operation = OpeningOperation::Sliding;
        }
        let svg = render_storey_svg(&model, "storey:1", &SvgOptions::default()).unwrap();
        assert_eq!(svg.matches("sliding-leaf").count(), 2);
        assert!(!svg.contains(r#"stroke-dasharray="3,2""#));
    }

    fn mep_model() -> BimboModel {
        use bimbo_schema::{
            MepDomain, MepNodeEntity, MepNodeKind, MepSegmentEntity, MepSegmentKind,
            MepSystemEntity,
        };

        let mut model = base_model();
        model.entities.insert(
            "prof:pipe".into(),
            Arc::new(Entity::ProfileType(ProfileTypeEntity {
                id: "prof:pipe".into(),
                name: "DN50".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Pipe,
                profile: Profile2::Circle { radius: 0.05 },
                material_id: "mat:concrete".into(),
                roughness_m: None,
                insulation_material_id: None,
            })),
        );
        model.entities.insert(
            "ft:valve".into(),
            Arc::new(Entity::FamilyType(FamilyTypeEntity {
                id: "ft:valve".into(),
                name: "Inline Valve".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::Valve,
                hosting: HostingMode::Inline,
                shape: ShapeAsset::Primitives {
                    items: vec![SolidPrim::Box {
                        min: [-0.1, -0.1, -0.1],
                        max: [0.1, 0.1, 0.1],
                        material_id: None,
                    }],
                },
                connectors: Vec::new(),
                allow_scale_override: false,
                ifc_class_hint: None,
            })),
        );
        model.entities.insert(
            "sys:cw".into(),
            Arc::new(Entity::MepSystem(MepSystemEntity {
                id: "sys:cw".into(),
                name: "Cold Water".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                domain: MepDomain::ColdWater,
                color: "#1E88E5".into(),
                source_instance_id: None,
                specs: None,
            })),
        );
        model.entities.insert(
            "n:1".into(),
            Arc::new(Entity::MepNode(MepNodeEntity {
                id: "n:1".into(),
                name: "Start".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                position: [1.0, 1.0, 1.5],
                kind: MepNodeKind::Cap,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            })),
        );
        model.entities.insert(
            "n:2".into(),
            Arc::new(Entity::MepNode(MepNodeEntity {
                id: "n:2".into(),
                name: "Elbow".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                position: [5.0, 1.0, 1.5],
                kind: MepNodeKind::Elbow,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            })),
        );
        model.entities.insert(
            "n:3".into(),
            Arc::new(Entity::MepNode(MepNodeEntity {
                id: "n:3".into(),
                name: "End".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                position: [6.0, 2.0, 2.5],
                kind: MepNodeKind::Cap,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            })),
        );
        model.entities.insert(
            "seg:straight".into(),
            Arc::new(Entity::MepSegment(MepSegmentEntity {
                id: "seg:straight".into(),
                name: "Straight Pipe".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepSegmentKind::Pipe,
                type_id: "prof:pipe".into(),
                start_node_id: "n:1".into(),
                end_node_id: "n:2".into(),
                mid_point: None,
                roll_rad: 0.0,
                insulation_thickness: Some(0.03),
                hosted_in_carrier_id: None,
            })),
        );
        model.entities.insert(
            "seg:curved".into(),
            Arc::new(Entity::MepSegment(MepSegmentEntity {
                id: "seg:curved".into(),
                name: "Curved Transition".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepSegmentKind::Pipe,
                type_id: "prof:pipe".into(),
                start_node_id: "n:2".into(),
                end_node_id: "n:3".into(),
                mid_point: Some([5.7, 1.3, 2.0]),
                roll_rad: 0.0,
                insulation_thickness: None,
                hosted_in_carrier_id: None,
            })),
        );
        model.entities.insert(
            "fi:valve".into(),
            Arc::new(Entity::FamilyInstance(FamilyInstanceEntity {
                id: "fi:valve".into(),
                name: "Main Valve".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta {
                    mark: Some("V-01".into()),
                    ..EntityMeta::default()
                },
                type_id: "ft:valve".into(),
                placement: HostPlacement::Inline {
                    segment_id: "seg:straight".into(),
                    param_t: 0.5,
                    roll_rad: 0.0,
                },
                mirrored: false,
                material_override_id: None,
                scale: None,
            })),
        );

        model
    }

    #[test]
    fn mep_bishop_sweep_insulation_inline_and_svg() {
        let model = mep_model();
        assert_eq!(validate_model(&model), Ok(()));
        let plan = build_render_plan(&model, &RenderPlanOptions::default());

        let straight_meshes: Vec<&RenderMesh> = plan
            .meshes
            .iter()
            .filter(|m| m.entity_id == "seg:straight")
            .collect();
        assert_eq!(straight_meshes.len(), 2); // core + translucent insulation shell
        assert_eq!(straight_meshes[0].color, "#1E88E5");
        assert!((straight_meshes[0].opacity - 1.0).abs() < 1e-6);
        assert_mesh_integrity(straight_meshes[0]);
        assert!((straight_meshes[1].opacity - 0.35).abs() < 1e-6);
        assert_mesh_integrity(straight_meshes[1]);
        assert!(mesh_signed_volume(straight_meshes[1]) > mesh_signed_volume(straight_meshes[0]));

        let curved_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "seg:curved")
            .expect("curved segment mesh");
        assert_mesh_integrity(curved_mesh);

        let node_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "n:2")
            .expect("node sphere mesh");
        assert_eq!(node_mesh.entity_type, EntityType::MepNode);
        assert_eq!(node_mesh.color, "#1E88E5");
        assert_mesh_integrity(node_mesh);

        let valve_mesh = plan
            .meshes
            .iter()
            .find(|m| m.entity_id == "fi:valve")
            .expect("inline valve mesh");
        assert_mesh_integrity(valve_mesh);
        // Valve at midpoint of [1,1,1.5]..[5,1,1.5] -> x=3.0, y=1.0, z=1.5
        assert!(valve_mesh.aabb.min[0] > 2.85 && valve_mesh.aabb.max[0] < 3.15);
        assert!(valve_mesh.aabb.min[2] > 1.35 && valve_mesh.aabb.max[2] < 1.65);

        let svg = render_storey_svg(&model, "storey:1", &SvgOptions::default()).unwrap();
        assert!(svg.contains(r#"id="mep""#));
        assert!(svg.contains(r#"data-entity-id="seg:straight""#));
        assert!(svg.contains(r#"data-entity-id="n:2""#));
        assert!(svg.contains(r##"stroke="#1E88E5""##));
        assert!(svg.contains("V-01"));
        assert!(svg.contains(r#"data-entity-id="seg:curved" data-system-id="sys:cw""#));
        assert!(svg.contains(r#"data-entity-id="n:1" data-system-id="sys:cw""#));
        assert!(svg.contains(r#"data-entity-id="fi:valve""#));
        assert!(svg.find(r#"id="family-instances""#).unwrap() < svg.find(r#"id="mep""#).unwrap());
    }

    fn assert_floor(model: &BimboModel, sid: &str, present: &[&str], absent: &[&str]) {
        assert_eq!(validate_model(model), Ok(()));
        let opts = RenderPlanOptions {
            storey_ids: Some(vec![sid.into()]),
            ..Default::default()
        };
        let plan = build_render_plan(model, &opts);
        let svg = render_storey_svg(model, sid, &SvgOptions::default()).unwrap();
        for &id in present.iter().chain(absent) {
            let expected = present.contains(&id);
            assert_eq!(
                plan.meshes.iter().any(|m| m.entity_id == id),
                expected,
                "mesh {id} on {sid}"
            );
            assert_eq!(
                svg.contains(&format!(r#"data-entity-id="{id}""#)),
                expected,
                "SVG {id} on {sid}"
            );
        }
    }

    #[test]
    fn mep_floor_views_respect_frames_tags_and_risers() {
        let mut model = mep_model();
        add_entity(
            &mut model,
            Entity::Building(BuildingEntity {
                id: "south".into(),
                name: "South".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Other,
            }),
        );
        for wing in ["a", "b"] {
            add_entity(
                &mut model,
                Entity::Section(SectionEntity {
                    id: wing.into(),
                    name: wing.into(),
                    parent: Some("bldg:1".into()),
                    meta: EntityMeta::default(),
                    placement: Placement2 {
                        position: [10.0, 20.0, 7.0],
                        rotation_z: FRAC_PI_2,
                    },
                    section_code: None,
                }),
            );
        }
        for (id, parent, elevation) in [
            ("south1", "south", 0.0),
            ("south2", "south", 10.0),
            ("a1", "a", 0.0),
            ("a2", "a", 3.0),
            ("a3", "a", 6.0),
            ("b2", "b", 3.0),
        ] {
            add_entity(
                &mut model,
                Entity::Storey(StoreyEntity {
                    id: id.into(),
                    name: id.into(),
                    parent: Some(parent.into()),
                    meta: EntityMeta::default(),
                    elevation,
                    height: 3.0,
                    kind: StoreyKind::Typical,
                }),
            );
        }

        let all = [
            "n:1",
            "n:2",
            "n:3",
            "seg:straight",
            "seg:curved",
            "fi:valve",
        ];
        assert_floor(&model, "south1", &[], &all);

        // A pipe lying exactly at the datum belongs to the upper of two floors.
        if let Entity::MepSystem(sys) = Arc::make_mut(model.entities.get_mut("sys:cw").unwrap()) {
            sys.parent = Some("a".into());
            sys.name = "Cold <Water> & supply".into();
        }
        model.entities.remove("seg:curved");
        model.entities.remove("n:3");
        for id in ["n:1", "n:2"] {
            if let Entity::MepNode(n) = Arc::make_mut(model.entities.get_mut(id).unwrap()) {
                n.storey_id = None;
                n.position[2] = 3.0;
            }
        }
        let pipe = ["n:1", "n:2", "seg:straight", "fi:valve"];
        assert_floor(&model, "a1", &[], &pipe);
        assert_floor(&model, "a2", &pipe, &[]);
        assert_floor(&model, "b2", &[], &pipe);
        assert_floor(&model, "south2", &[], &pipe);

        // A site riser passes through an intermediate storey in wing A.
        if let Entity::MepSystem(sys) = Arc::make_mut(model.entities.get_mut("sys:cw").unwrap()) {
            sys.parent = Some("site:main".into());
        }
        for (id, sid, z) in [("n:1", "a1", 8.5), ("n:2", "a3", 14.5)] {
            if let Entity::MepNode(n) = Arc::make_mut(model.entities.get_mut(id).unwrap()) {
                n.storey_id = Some(sid.into());
                n.position = [9.0, 21.0, z];
            }
        }
        assert_floor(&model, "a2", &["seg:straight", "fi:valve"], &["n:1", "n:2"]);
        assert_floor(&model, "b2", &[], &pipe);
        assert_floor(&model, "south2", &[], &pipe);
        let svg = render_storey_svg(&model, "a2", &SvgOptions::default()).unwrap();
        assert!(svg.contains("Vertical run · Cold &lt;Water&gt; &amp; supply"));
        assert!(!svg.contains("<Water>"));
    }

    #[test]
    fn filtered_segments_and_inline_devices_follow_network_and_endpoint_phases() {
        use bimbo_schema::{PhaseEntity, PhaseKind, PhaseSpan};
        let mut model = mep_model();
        for (id, order) in [("ph:before", 0), ("ph:after", 1)] {
            add_entity(
                &mut model,
                Entity::Phase(PhaseEntity {
                    id: id.into(),
                    name: id.into(),
                    parent: Some("site:main".into()),
                    meta: EntityMeta::default(),
                    order,
                    kind: PhaseKind::Stage,
                }),
            );
        }
        let later = Some(PhaseSpan {
            created_phase_id: "ph:after".into(),
            demolished_phase_id: None,
        });
        if let Entity::MepNode(n) = Arc::make_mut(model.entities.get_mut("n:1").unwrap()) {
            n.meta.phase = later.clone();
        }
        let early = RenderPlanOptions {
            phase_id: Some("ph:before".into()),
            ..Default::default()
        };
        let plan = build_render_plan(&model, &early);
        assert!(plan.meshes.iter().any(|m| m.entity_id == "seg:curved"));
        assert!(!plan
            .meshes
            .iter()
            .any(|m| matches!(m.entity_id.as_str(), "n:1" | "seg:straight" | "fi:valve")));
        if let Entity::MepSystem(sys) = Arc::make_mut(model.entities.get_mut("sys:cw").unwrap()) {
            sys.meta.phase = later;
        }
        assert_eq!(validate_model(&model), Ok(()));
        assert!(build_render_plan(&model, &early).meshes.is_empty());
        let late = RenderPlanOptions {
            phase_id: Some("ph:after".into()),
            ..Default::default()
        };
        assert_eq!(
            build_render_plan(&model, &late),
            build_render_plan(&model, &Default::default())
        );
    }

    #[test]
    fn t4_terrain_site_lofted_mass_covering_phase_and_rebar_toggle() {
        use bimbo_schema::{
            CoveringEntity, CoveringKind, CoveringSurface, Excavation, HeightField, LinearArray,
            MassEntity, MassForm, MassOperation, MassUsage, PhaseEntity, PhaseKind, PhaseSpan,
            RebarSpec, ReinforcementEntity, SiteElementEntity, SiteElementKind, SiteGeometry,
            TerrainEntity,
        };

        let mut model = base_model();
        model.entities.insert(
            "wall:1".into(),
            Arc::new(Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "Wall 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "wtype:200".into(),
                curve: Curve2::line([0.0, 0.0], [5.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            })),
        );
        model.entities.insert(
            "asm:cov".into(),
            Arc::new(Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:cov".into(),
                name: "Tile Finish".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Covering,
                layers: vec![MaterialLayer {
                    material_id: "mat:concrete".into(),
                    thickness: 0.03,
                    role: LayerRole::Finish,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            })),
        );
        model.entities.insert(
            "ph:1".into(),
            Arc::new(Entity::Phase(PhaseEntity {
                id: "ph:1".into(),
                name: "Existing".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                order: 1,
                kind: PhaseKind::Existing,
            })),
        );
        model.entities.insert(
            "ph:2".into(),
            Arc::new(Entity::Phase(PhaseEntity {
                id: "ph:2".into(),
                name: "Phase 2".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                order: 2,
                kind: PhaseKind::NewConstruction,
            })),
        );
        model.entities.insert(
            "terr:1".into(),
            Arc::new(Entity::Terrain(TerrainEntity {
                id: "terr:1".into(),
                name: "Site Ground".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                type_id: None,
                surface: HeightField {
                    boundary: rect_region(-5.0, -5.0, 20.0, 20.0),
                    points: vec![[0.0, 0.0, 0.0], [15.0, 15.0, 1.0]],
                    breaklines: Vec::new(),
                },
                base_thickness: 2.0,
                excavations: vec![Excavation {
                    geometry: rect_region(1.0, 1.0, 6.0, 6.0),
                    bottom_elevation: -1.5,
                }],
            })),
        );
        model.entities.insert(
            "se:road".into(),
            Arc::new(Entity::SiteElement(SiteElementEntity {
                id: "se:road".into(),
                name: "Road".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                kind: SiteElementKind::Road,
                type_id: None,
                geometry: SiteGeometry::Corridor {
                    path: vec![Curve2::line([-4.0, -3.0], [16.0, -3.0])],
                    width: 3.0,
                },
                elevation_offset: 0.1,
                drape_on_terrain: true,
            })),
        );
        model.entities.insert(
            "cov:1".into(),
            Arc::new(Entity::Covering(CoveringEntity {
                id: "cov:1".into(),
                name: "Floor Tiles".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    phase: Some(PhaseSpan {
                        created_phase_id: "ph:1".into(),
                        demolished_phase_id: Some("ph:2".into()),
                    }),
                    ..EntityMeta::default()
                },
                type_id: "asm:cov".into(),
                kind: CoveringKind::Flooring,
                host_id: None,
                surface: CoveringSurface::Horizontal {
                    geometry: rect_region(0.0, 0.0, 4.0, 4.0),
                    elevation_offset: 0.0,
                    extrude_up: true,
                },
            })),
        );
        // Lofted mass: 2x2 base -> 1x1 top, height 3.0 -> analytical volume = 7.0 m3
        model.entities.insert(
            "mass:loft".into(),
            Arc::new(Entity::Mass(MassEntity {
                id: "mass:loft".into(),
                name: "Lofted Tower".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    phase: Some(PhaseSpan {
                        created_phase_id: "ph:2".into(),
                        demolished_phase_id: None,
                    }),
                    ..EntityMeta::default()
                },
                operation: MassOperation::Solid,
                usage: MassUsage::Commercial,
                form: MassForm::Lofted {
                    base: Polygon2 {
                        outer: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
                        holes: Vec::new(),
                    },
                    top: Polygon2 {
                        outer: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                        holes: Vec::new(),
                    },
                    base_offset: 0.0,
                    height: 3.0,
                },
                nominal_depth: None,
            })),
        );
        model.entities.insert(
            "rebar:1".into(),
            Arc::new(Entity::Reinforcement(ReinforcementEntity {
                id: "rebar:1".into(),
                name: "Wall Rebar".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                material_id: "mat:concrete".into(),
                diameter: 0.02,
                grade: "B500B".into(),
                spec: RebarSpec::BarSet {
                    path: vec![Curve3::Line {
                        start: [0.5, 0.0, 0.2],
                        end: [4.5, 0.0, 0.2],
                    }],
                    bend_radius: 0.03,
                    distribution: Some(LinearArray {
                        direction: [0.0, 0.0, 1.0],
                        spacing: 0.2,
                        count: 4,
                    }),
                },
            })),
        );

        assert_eq!(validate_model(&model), Ok(()));

        // Default options: include_rebar = false, phase_id = None
        let plan_default = build_render_plan(&model, &RenderPlanOptions::default());
        assert!(
            !plan_default
                .meshes
                .iter()
                .any(|m| m.entity_type == EntityType::Reinforcement),
            "rebar should be omitted when include_rebar=false"
        );
        let terr_mesh = plan_default
            .meshes
            .iter()
            .find(|m| m.entity_id == "terr:1")
            .expect("terrain mesh");
        assert_mesh_integrity(terr_mesh);
        assert!(terr_mesh.aabb.min[2] < -1.5);

        let se_mesh = plan_default
            .meshes
            .iter()
            .find(|m| m.entity_id == "se:road")
            .expect("site element mesh");
        assert_mesh_integrity(se_mesh);

        let cov_mesh = plan_default
            .meshes
            .iter()
            .find(|m| m.entity_id == "cov:1")
            .expect("covering mesh");
        assert_mesh_integrity(cov_mesh);

        let mass_mesh = plan_default
            .meshes
            .iter()
            .find(|m| m.entity_id == "mass:loft")
            .expect("lofted mass mesh");
        assert_mesh_integrity(mass_mesh);
        assert!((mesh_signed_volume(mass_mesh) - 7.0).abs() < 1e-6);

        // include_rebar = true + phase_id = ph:2 -> rebar visible, mass visible, cov:1 demolished!
        let plan_ph2 = build_render_plan(
            &model,
            &RenderPlanOptions {
                phase_id: Some("ph:2".into()),
                include_rebar: true,
                ..Default::default()
            },
        );
        assert!(plan_ph2
            .meshes
            .iter()
            .any(|m| m.entity_id == "rebar:1" && m.entity_type == EntityType::Reinforcement));
        assert!(plan_ph2.meshes.iter().any(|m| m.entity_id == "mass:loft"));
        assert!(!plan_ph2.meshes.iter().any(|m| m.entity_id == "cov:1"));

        // phase_id = ph:1 -> cov:1 visible, mass:loft not created yet!
        let plan_ph1 = build_render_plan(
            &model,
            &RenderPlanOptions {
                phase_id: Some("ph:1".into()),
                ..Default::default()
            },
        );
        assert!(plan_ph1.meshes.iter().any(|m| m.entity_id == "cov:1"));
        assert!(!plan_ph1.meshes.iter().any(|m| m.entity_id == "mass:loft"));

        // SVG floorplan on Ground storey contains site, coverings, masses layers
        let svg = render_storey_svg(&model, "storey:1", &SvgOptions::default()).unwrap();
        assert!(svg.contains(r#"id="site""#));
        assert!(svg.contains(r#"id="coverings""#));
        assert!(svg.contains(r#"id="masses""#));
    }

    #[test]
    fn partial_render_plan_filters_output_but_resolves_dependencies() {
        let mut model = base_model();
        for (id, x0) in [("wall:1", 0.0), ("wall:2", 10.0)] {
            add_entity(
                &mut model,
                Entity::Wall(WallEntity {
                    id: id.into(),
                    name: format!("Wall {id}"),
                    parent: Some("storey:1".into()),
                    meta: EntityMeta::default(),
                    type_id: "wtype:200".into(),
                    curve: Curve2::line([x0, 0.0], [x0 + 4.0, 0.0]),
                    base_offset: 0.0,
                    span: VerticalSpan::Fixed { height: 3.0 },
                    alignment: WallAlignment::Center,
                    structural: false,
                    room_bounding: true,
                    join_policy: JoinPolicy::Auto,
                    slant_rad: 0.0,
                }),
            );
        }
        assert_eq!(validate_model(&model), Ok(()));

        let opts = RenderPlanOptions::default();
        let full = build_render_plan(&model, &opts);
        assert_eq!(full.meshes.len(), 2);

        let ids = std::collections::BTreeSet::from(["wall:1".to_owned()]);
        let partial = build_render_plan_partial(&model, &opts, &ids);
        assert_eq!(partial.revision, model.revision);
        assert_eq!(partial.meshes.len(), 1);
        assert_eq!(partial.meshes[0].entity_id, "wall:1");
        assert_eq!(partial.meshes[0].positions.len(), 24);
        assert!(partial.instances.is_empty());
        assert!(partial.lines.is_empty());
    }

    fn assert_template_integrity(tmpl: &RenderTemplate) {
        assert_eq!(tmpl.positions.len(), tmpl.normals.len());
        assert_eq!(tmpl.indices.len() % 3, 0);
        for p in &tmpl.positions {
            assert!(p.iter().all(|v| v.is_finite()));
        }
        for &idx in &tmpl.indices {
            assert!((idx as usize) < tmpl.positions.len());
        }
        for n in &tmpl.normals {
            assert!(n.iter().all(|v| v.is_finite()));
            let mag = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((mag - 1.0).abs() < 1e-9);
        }
        for tri in tmpl.indices.chunks_exact(3) {
            let p0 = tmpl.positions[tri[0] as usize];
            let p1 = tmpl.positions[tri[1] as usize];
            let p2 = tmpl.positions[tri[2] as usize];
            let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let gn = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let n0 = tmpl.normals[tri[0] as usize];
            let dot = gn[0] * n0[0] + gn[1] * n0[1] + gn[2] * n0[2];
            assert!(dot >= -1e-9);
        }
    }

    fn mat4_det3(m: &[f64; 16]) -> f64 {
        m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9])
            + m[8] * (m[1] * m[6] - m[2] * m[5])
    }

    fn assert_aabb_close(a: &bimbo_schema::Aabb3, b: &bimbo_schema::Aabb3, tol: f64) {
        for k in 0..3 {
            assert!(
                (a.min[k] - b.min[k]).abs() < tol,
                "min[{k}] mismatch: {} vs {}",
                a.min[k],
                b.min[k]
            );
            assert!(
                (a.max[k] - b.max[k]).abs() < tol,
                "max[{k}] mismatch: {} vs {}",
                a.max[k],
                b.max[k]
            );
        }
    }

    #[test]
    fn geometry_quality_controls_mep_tessellation_and_defaults_to_export() {
        let defaults = RenderPlanOptions::default();
        assert_eq!(defaults.quality, GeometryQuality::Export);
        assert!(!defaults.instanced);

        let model = mep_model();
        let mut counts = Vec::new();
        for quality in [
            GeometryQuality::Interactive,
            GeometryQuality::Review,
            GeometryQuality::Export,
        ] {
            let plan = build_render_plan(
                &model,
                &RenderPlanOptions {
                    quality,
                    ..Default::default()
                },
            );
            let node = plan
                .meshes
                .iter()
                .find(|m| m.entity_id == "n:2")
                .expect("node mesh");
            let pipe = plan
                .meshes
                .iter()
                .find(|m| m.entity_id == "seg:straight" && (m.opacity - 1.0).abs() < 1e-6)
                .expect("straight pipe mesh");
            assert_mesh_integrity(node);
            assert_mesh_integrity(pipe);

            // Straight circular pipe end caps keep sharp axial normals while sidewalls are radial.
            let radial_count = pipe.normals.iter().filter(|n| n[0].abs() < 1e-9).count();
            let cap_count = pipe
                .normals
                .iter()
                .filter(|n| (n[0].abs() - 1.0).abs() < 1e-9)
                .count();
            assert!(radial_count > 0 && cap_count > 0);
            assert_eq!(radial_count + cap_count, pipe.normals.len());

            counts.push((
                node.positions.len(),
                node.indices.len() / 3,
                pipe.positions.len(),
                pipe.indices.len() / 3,
            ));
        }

        // Interactive < Review < Export for both MepNode and circular MepSegment
        assert!(counts[0].0 < counts[1].0 && counts[1].0 < counts[2].0);
        assert!(counts[0].1 < counts[1].1 && counts[1].1 < counts[2].1);
        assert!(counts[0].2 < counts[1].2 && counts[1].2 < counts[2].2);
        assert!(counts[0].3 < counts[1].3 && counts[1].3 < counts[2].3);
        assert_eq!(counts[0], (34, 64, 32, 28));
        assert_eq!(counts[1], (42, 80, 40, 36));
        assert_eq!(counts[2], (114, 224, 64, 60));
    }

    #[test]
    fn instanced_mep_templates_transforms_fallback_partial_and_bmbp_v2() {
        use bimbo_schema::{MepNodeEntity, MepNodeKind, MepSegmentEntity, MepSegmentKind};

        let mut model = mep_model();
        // Rotate building frame to verify sys_frame transform composition.
        if let Entity::Building(bldg) = Arc::make_mut(model.entities.get_mut("bldg:1").unwrap()) {
            bldg.placement = Placement2 {
                position: [10.0, -4.0, 2.0],
                rotation_z: 0.7,
            };
        }
        // Add a rectangular duct with roll_rad and insulation, plus a vertical pipe and a Pipe-profile segment.
        model.entities.insert(
            "prof:rect".into(),
            Arc::new(Entity::ProfileType(ProfileTypeEntity {
                id: "prof:rect".into(),
                name: "400x250".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Duct,
                profile: Profile2::Rect {
                    width: 0.4,
                    height: 0.25,
                },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: Some("mat:glass".into()),
            })),
        );
        model.entities.insert(
            "prof:hollow".into(),
            Arc::new(Entity::ProfileType(ProfileTypeEntity {
                id: "prof:hollow".into(),
                name: "Hollow Pipe".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Pipe,
                profile: Profile2::Pipe {
                    outer_diameter: 0.12,
                    wall_thickness: 0.01,
                },
                material_id: "mat:steel".into(),
                roughness_m: None,
                insulation_material_id: None,
            })),
        );
        model.entities.insert(
            "n:4".into(),
            Arc::new(Entity::MepNode(MepNodeEntity {
                id: "n:4".into(),
                name: "Duct End".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                position: [1.0, 5.0, 2.0],
                kind: MepNodeKind::Cap,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            })),
        );
        model.entities.insert(
            "n:5".into(),
            Arc::new(Entity::MepNode(MepNodeEntity {
                id: "n:5".into(),
                name: "Riser Top".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                position: [1.0, 1.0, 5.5],
                kind: MepNodeKind::Cap,
                storey_id: Some("storey:1".into()),
                port_ref: None,
                fitting_instance_id: None,
            })),
        );
        model.entities.insert(
            "seg:rect".into(),
            Arc::new(Entity::MepSegment(MepSegmentEntity {
                id: "seg:rect".into(),
                name: "Supply Duct".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepSegmentKind::Duct,
                type_id: "prof:rect".into(),
                start_node_id: "n:1".into(),
                end_node_id: "n:4".into(),
                mid_point: None,
                roll_rad: 0.55,
                insulation_thickness: Some(0.025),
                hosted_in_carrier_id: None,
            })),
        );
        model.entities.insert(
            "seg:riser".into(),
            Arc::new(Entity::MepSegment(MepSegmentEntity {
                id: "seg:riser".into(),
                name: "Vertical Riser".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepSegmentKind::Pipe,
                type_id: "prof:pipe".into(),
                start_node_id: "n:1".into(),
                end_node_id: "n:5".into(),
                mid_point: None,
                roll_rad: 0.2,
                insulation_thickness: None,
                hosted_in_carrier_id: None,
            })),
        );
        model.entities.insert(
            "seg:hollow".into(),
            Arc::new(Entity::MepSegment(MepSegmentEntity {
                id: "seg:hollow".into(),
                name: "Hollow Pipe".into(),
                parent: Some("sys:cw".into()),
                meta: EntityMeta::default(),
                kind: MepSegmentKind::Pipe,
                type_id: "prof:hollow".into(),
                start_node_id: "n:4".into(),
                end_node_id: "n:5".into(),
                mid_point: None,
                roll_rad: 0.0,
                insulation_thickness: None,
                hosted_in_carrier_id: None,
            })),
        );
        assert_eq!(validate_model(&model), Ok(()));

        for quality in [
            GeometryQuality::Interactive,
            GeometryQuality::Review,
            GeometryQuality::Export,
        ] {
            let flat = build_render_plan(
                &model,
                &RenderPlanOptions {
                    quality,
                    instanced: false,
                    ..Default::default()
                },
            );
            let inst = build_render_plan(
                &model,
                &RenderPlanOptions {
                    quality,
                    instanced: true,
                    ..Default::default()
                },
            );

            assert_eq!(inst.templates.len(), 3);
            for tmpl in &inst.templates {
                assert_template_integrity(tmpl);
            }

            // Nodes (5) + straight pipe (core+ins=2) + rect duct (core+ins=2) + vertical riser (1) = 10
            assert_eq!(inst.template_instances.len(), 10);
            for ti in &inst.template_instances {
                assert!(
                    mat4_det3(&ti.transform) > 0.0,
                    "negative determinant on {}",
                    ti.entity_id
                );
                // Match AABB against corresponding non-instanced RenderMesh within 1e-3 m
                let flat_mesh = flat
                    .meshes
                    .iter()
                    .find(|m| m.entity_id == ti.entity_id && m.name == ti.name)
                    .expect("corresponding non-instanced mesh");
                assert_aabb_close(&ti.aabb, &flat_mesh.aabb, 1e-3);
            }

            // Curved segment and non-circle/non-rect hollow pipe fall back to meshes
            assert!(inst.meshes.iter().any(|m| m.entity_id == "seg:curved"));
            assert!(inst.meshes.iter().any(|m| m.entity_id == "seg:hollow"));
            assert!(!inst.meshes.iter().any(|m| m.entity_id == "seg:straight"));
            assert!(!inst.meshes.iter().any(|m| m.entity_id == "seg:rect"));
            assert!(!inst.meshes.iter().any(|m| m.entity_id == "n:1"));

            // world_aabb matches non-instanced plan
            assert_aabb_close(
                inst.world_aabb.as_ref().unwrap(),
                flat.world_aabb.as_ref().unwrap(),
                1e-3,
            );
        }

        // Partial build filters template_instances and only emits used templates
        let partial_ids = std::collections::BTreeSet::from(["seg:rect".to_owned()]);
        let partial = build_render_plan_partial(
            &model,
            &RenderPlanOptions {
                quality: GeometryQuality::Interactive,
                instanced: true,
                ..Default::default()
            },
            &partial_ids,
        );
        assert!(partial.meshes.is_empty());
        assert_eq!(partial.templates.len(), 1);
        assert_eq!(partial.template_instances.len(), 2);
        assert!(partial
            .template_instances
            .iter()
            .all(|ti| ti.entity_id == "seg:rect"));

        // BMBP v2 round-trip on the full instanced plan
        let inst_export = build_render_plan(
            &model,
            &RenderPlanOptions {
                quality: GeometryQuality::Review,
                instanced: true,
                ..Default::default()
            },
        );
        let v2_bytes = encode_render_plan_binary_v2_for_doc("doc:mep", &inst_export).unwrap();
        let decoded = decode_render_plan_binary_with_metadata(&v2_bytes).unwrap();
        assert_eq!(decoded.metadata.doc_id, "doc:mep");
        assert_eq!(decoded.plan.templates.len(), inst_export.templates.len());
        assert_eq!(
            decoded.plan.template_instances.len(),
            inst_export.template_instances.len()
        );
        for (a, b) in inst_export
            .template_instances
            .iter()
            .zip(decoded.plan.template_instances.iter())
        {
            assert_eq!(a.entity_id, b.entity_id);
            assert_eq!(a.template_id, b.template_id);
            assert_aabb_close(&a.aabb, &b.aabb, 1e-4);
        }
    }

    #[test]
    fn family_mirrored_scaled_sphere_and_cylinder_maintain_outward_smooth_normals() {
        let mut model = base_model();
        add_entity(
            &mut model,
            Entity::FamilyType(FamilyTypeEntity {
                id: "ft:prim".into(),
                name: "Smooth Prims".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: ComponentCategory::HvacEquipment,
                hosting: HostingMode::Free,
                shape: ShapeAsset::Primitives {
                    items: vec![
                        SolidPrim::Sphere {
                            center: [0.0, 0.0, 1.0],
                            radius: 0.4,
                            material_id: Some("mat:steel".into()),
                        },
                        SolidPrim::Cylinder {
                            base: [2.0, 0.0, 0.0],
                            radius: 0.25,
                            height: 1.5,
                            axis: [0.0, 0.0, 1.0],
                            material_id: Some("mat:concrete".into()),
                        },
                    ],
                },
                connectors: Vec::new(),
                allow_scale_override: true,
                ifc_class_hint: None,
            }),
        );
        add_entity(
            &mut model,
            Entity::FamilyInstance(FamilyInstanceEntity {
                id: "fi:mirrored".into(),
                name: "Mirrored Scaled".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "ft:prim".into(),
                placement: HostPlacement::Free {
                    placement: Placement3 {
                        position: [3.0, 4.0, 0.0],
                        rotation: quat_from_z_angle(0.4),
                    },
                },
                mirrored: true,
                material_override_id: None,
                scale: Some([2.0, 1.0, 1.5]),
            }),
        );
        assert_eq!(validate_model(&model), Ok(()));
        let plan = build_render_plan(&model, &RenderPlanOptions::default());
        let prim_meshes: Vec<&RenderMesh> = plan
            .meshes
            .iter()
            .filter(|m| m.entity_id == "fi:mirrored")
            .collect();
        assert_eq!(prim_meshes.len(), 2);
        for m in prim_meshes {
            assert_mesh_integrity(m);
        }
    }
}
