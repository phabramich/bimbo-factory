//! Layer 3: pure deterministic Intent -> PatchTransaction compiler and soft model diagnostics.

pub mod compiler;
pub mod diagnostics;
pub mod id_gen;
pub mod intent;
pub mod normalize;

pub use compiler::{compile_intent, CompiledIntent, IntentError};
pub use diagnostics::{check_model, Diagnostic, DiagnosticSeverity};
pub use id_gen::{IdGenerator, SequentialIdGenerator, UuidIdGenerator};
pub use intent::{BatchItem, Intent, ResizeStoreyMode};
pub use normalize::{normalize_color, normalize_polygon, normalize_region2};

pub fn intent_json_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Intent)).unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use bimbo_schema::{
        apply_patch, ring_signed_area, validate_model, AssemblyUsage, BimboModel, BuildingKind,
        ComponentCategory, ConnectorDef, CurtainOverrides, Curve2, Curve3, CurveLoop2, Entity,
        EntityMeta, FlowDirection, FootingGeometry, FootingKind, GridLayoutRule, HostPlacement,
        HostingMode, JoinPolicy, LayerRole, MaterialCategory, MaterialLayer, MemberRole, MepDomain,
        MeshFormat, OpeningKind, OpeningOperation, OpeningPlacement, Placement2, Placement3,
        Polygon2, Profile2, ProfileUsage, RailingSource, RampPart, Region2, RoofForm,
        SectionJustify, ShapeAsset, SlabKind, SolidPrim, SpaceFunction, StairConstruction,
        StairPart, StoreyKind, VerticalSpan, WallAlignment, WallSide, WorldPlacement, ZoneKind,
    };

    use super::*;

    fn empty_model() -> BimboModel {
        BimboModel::empty_site("site:main", "Main Site")
    }

    fn apply_compiled(model: &BimboModel, compiled: &CompiledIntent) -> BimboModel {
        let next = apply_patch(model, &compiled.patch).unwrap();
        assert_eq!(validate_model(&next), Ok(()));
        next
    }

    fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: vec![],
        })
    }

    fn seed_full_model() -> BimboModel {
        let model = empty_model();
        let mut gen = SequentialIdGenerator::new();
        let batch = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$mat".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "Concrete".into(),
                        category: MaterialCategory::Concrete,
                        color: "#bfbfbf".into(),
                        opacity: 1.0,
                        density_kg_m3: Some(2400.0),
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$wt".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Wall 200".into(),
                        usage: AssemblyUsage::Wall,
                        layers: vec![MaterialLayer {
                            material_id: "$mat".into(),
                            thickness: 0.2,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$st".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Slab 250".into(),
                        usage: AssemblyUsage::Slab,
                        layers: vec![MaterialLayer {
                            material_id: "$mat".into(),
                            thickness: 0.25,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$bldg".into()),
                    intent: Box::new(Intent::CreateBuilding {
                        id: None,
                        name: "Building A".into(),
                        placement: Placement2::default(),
                        kind: BuildingKind::Residential,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$grid".into()),
                    intent: Box::new(Intent::CreateGridAxis {
                        id: None,
                        parent_id: None,
                        building_id: Some("$bldg".into()),
                        section_id: None,
                        name: "Axis A".into(),
                        curve: None,
                        start: Some([0.0, 0.0]),
                        end: Some([0.0, 10.0]),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$storey".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        building_id: Some("$bldg".into()),
                        section_id: None,
                        name: "Level 1".into(),
                        elevation: 0.0,
                        height: 3.0,
                        kind: StoreyKind::Ground,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$wall".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$storey".into(),
                        type_id: "$wt".into(),
                        name: "South Wall".into(),
                        curve: None,
                        start: Some([0.0, 0.0]),
                        end: Some([6.0, 0.0]),
                        base_offset: 0.0,
                        span: None,
                        height: None,
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$open".into()),
                    intent: Box::new(Intent::CreateOpening {
                        id: None,
                        host_id: Some("$wall".into()),
                        wall_id: None,
                        name: "Door 1".into(),
                        kind: OpeningKind::Door,
                        type_id: None,
                        placement: None,
                        offset_along_axis: Some(1.0),
                        sill_height: Some(0.0),
                        width: Some(1.0),
                        height: Some(2.1),
                        flip_facing: false,
                        flip_hand: false,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$slab".into()),
                    intent: Box::new(Intent::CreateSlab {
                        id: None,
                        storey_id: "$storey".into(),
                        type_id: "$st".into(),
                        name: "Ground Slab".into(),
                        kind: SlabKind::Floor,
                        geometry: rect_region(0.0, 0.0, 6.0, 4.0),
                        elevation_offset: 0.0,
                        slope: None,
                        structural: true,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$space".into()),
                    intent: Box::new(Intent::CreateSpace {
                        id: None,
                        storey_id: "$storey".into(),
                        name: "Living".into(),
                        function: SpaceFunction::Living,
                        number: Some("101".into()),
                        geometry: rect_region(0.2, 0.2, 5.8, 3.8),
                        base_offset: 0.0,
                        height: None,
                        unheated: false,
                        meta: None,
                    }),
                },
            ],
        };

        let compiled = compile_intent(&model, &batch, "tx-seed", &mut gen).unwrap();
        assert_eq!(compiled.created_ids.len(), 10);
        assert!(compiled.updated_ids.is_empty());
        assert!(compiled.deleted_ids.is_empty());
        assert_eq!(compiled.patch.ops.len(), 1);
        assert_eq!(
            compiled.ref_map.get("$mat").map(String::as_str),
            Some("mat:1")
        );
        assert_eq!(
            compiled.ref_map.get("$wt").map(String::as_str),
            Some("asm:1")
        );
        assert_eq!(
            compiled.ref_map.get("$st").map(String::as_str),
            Some("asm:2")
        );
        assert_eq!(
            compiled.ref_map.get("$bldg").map(String::as_str),
            Some("bldg:1")
        );
        assert_eq!(
            compiled.ref_map.get("$grid").map(String::as_str),
            Some("grid:1")
        );
        assert_eq!(
            compiled.ref_map.get("$storey").map(String::as_str),
            Some("storey:1")
        );
        assert_eq!(
            compiled.ref_map.get("$wall").map(String::as_str),
            Some("wall:1")
        );
        assert_eq!(
            compiled.ref_map.get("$open").map(String::as_str),
            Some("open:1")
        );
        assert_eq!(
            compiled.ref_map.get("$slab").map(String::as_str),
            Some("slab:1")
        );
        assert_eq!(
            compiled.ref_map.get("$space").map(String::as_str),
            Some("space:1")
        );

        let next = apply_compiled(&model, &compiled);
        let Entity::Material(mat) = next.entities["mat:1"].as_ref() else {
            panic!("expected Material");
        };
        assert_eq!(mat.color, "#BFBFBF");

        let Entity::Wall(wall) = next.entities["wall:1"].as_ref() else {
            panic!("expected Wall");
        };
        assert_eq!(wall.span, VerticalSpan::Fixed { height: 3.0 });

        let Entity::Space(space) = next.entities["space:1"].as_ref() else {
            panic!("expected Space");
        };
        assert_eq!(space.height, 3.0);

        next
    }

    #[test]
    fn intent_schema_is_valid_json_object() {
        let schema = intent_json_schema();
        assert!(schema.is_object());
        assert!(schema.get("$schema").is_some());
    }

    #[test]
    fn batch_ref_chain_full_lifecycle() {
        let _model = seed_full_model();
    }

    #[test]
    fn update_site_preserves_omitted_and_clears_null_fields() {
        let model = empty_model();
        let mut gen = SequentialIdGenerator::new();

        let set_json = r##"{
            "type": "updateSite",
            "name": "Updated Site",
            "world": { "latitude": 55.75, "longitude": 37.61, "elevation": 150.0, "trueNorthRad": 0.0 },
            "boundary": { "kind": "polygon", "outer": [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0], [0.0, 0.0]] }
        }"##;
        let intent: Intent = serde_json::from_str(set_json).unwrap();
        let compiled = compile_intent(&model, &intent, "tx-1", &mut gen).unwrap();
        let m1 = apply_compiled(&model, &compiled);
        let site1 = m1.root_site().unwrap();
        assert_eq!(site1.name, "Updated Site");
        assert!(site1.world.is_some());
        let Some(Region2::Polygon(b1)) = site1.boundary.as_ref() else {
            panic!("expected Polygon boundary");
        };
        assert_eq!(b1.outer.len(), 4);
        assert!(ring_signed_area(&b1.outer) > 0.0);

        let clear_world_json = r##"{
            "type": "updateSite",
            "world": null
        }"##;
        let intent2: Intent = serde_json::from_str(clear_world_json).unwrap();
        let compiled2 = compile_intent(&m1, &intent2, "tx-2", &mut gen).unwrap();
        let m2 = apply_compiled(&m1, &compiled2);
        let site2 = m2.root_site().unwrap();
        assert_eq!(site2.name, "Updated Site");
        assert!(site2.world.is_none());
        assert!(site2.boundary.is_some());

        let noop_intent: Intent = serde_json::from_str(r#"{"type": "updateSite"}"#).unwrap();
        assert_eq!(
            compile_intent(&m2, &noop_intent, "tx-3", &mut gen),
            Err(IntentError::NoChanges)
        );
    }

    #[test]
    fn all_update_intents_happy_path() {
        let mut model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let upd_mat: Intent = serde_json::from_str(
            r##"{
                "type": "updateMaterial",
                "id": "mat:1",
                "name": "Reinforced Concrete",
                "category": "concrete",
                "color": "#aabbcc",
                "opacity": 0.9,
                "densityKgM3": null
            }"##,
        )
        .unwrap();
        let c = compile_intent(&model, &upd_mat, "u1", &mut gen).unwrap();
        assert_eq!(c.updated_ids, vec!["mat:1"]);
        model = apply_compiled(&model, &c);
        let Entity::Material(m) = model.entities["mat:1"].as_ref() else {
            panic!("expected Material");
        };
        assert_eq!(m.color, "#AABBCC");
        assert_eq!(m.density_kg_m3, None);

        let upd_asm = Intent::UpdateAssemblyType {
            id: "asm:1".into(),
            name: Some("Wall 250".into()),
            usage: None,
            layers: Some(vec![MaterialLayer {
                material_id: "mat:1".into(),
                thickness: 0.25,
                role: LayerRole::Structure,
            }]),
            fire_rating: Some(Some("REI-90".into())),
            acoustic_rw_db: None,
            meta: Some(EntityMeta {
                mark: Some("WT-250".into()),
                ..Default::default()
            }),
        };
        let c = compile_intent(&model, &upd_asm, "u2", &mut gen).unwrap();
        model = apply_compiled(&model, &c);

        let upd_bldg = Intent::UpdateBuilding {
            id: "bldg:1".into(),
            name: Some("Main Building".into()),
            placement: Some(Placement2 {
                position: [1.0, 2.0, 0.0],
                rotation_z: 0.5,
            }),
            kind: Some(BuildingKind::Commercial),
            meta: None,
        };
        let c = compile_intent(&model, &upd_bldg, "u4", &mut gen).unwrap();
        model = apply_compiled(&model, &c);

        let upd_grid = Intent::UpdateGridAxis {
            id: "grid:1".into(),
            name: Some("Axis A1".into()),
            curve: None,
            start: Some([0.0, -1.0]),
            end: Some([0.0, 12.0]),
            meta: None,
        };
        let c = compile_intent(&model, &upd_grid, "u5", &mut gen).unwrap();
        model = apply_compiled(&model, &c);

        let upd_storey = Intent::UpdateStorey {
            id: "storey:1".into(),
            name: Some("Ground Floor".into()),
            elevation: Some(-0.5),
            height: Some(3.2),
            kind: None,
            meta: None,
        };
        let c = compile_intent(&model, &upd_storey, "u6", &mut gen).unwrap();
        model = apply_compiled(&model, &c);

        let upd_wall = Intent::UpdateWall {
            id: "wall:1".into(),
            type_id: Some("asm:1".into()),
            name: Some("South Wall Updated".into()),
            curve: None,
            start: Some([0.0, 0.0]),
            end: Some([7.0, 0.0]),
            base_offset: Some(0.0),
            span: None,
            height: Some(3.2),
            alignment: Some(WallAlignment::Left),
            structural: Some(true),
            room_bounding: None,
            join_policy: None,
            slant_rad: None,
            meta: None,
        };
        let c = compile_intent(&model, &upd_wall, "u7", &mut gen).unwrap();
        model = apply_compiled(&model, &c);

        let upd_open = Intent::UpdateOpening {
            id: "open:1".into(),
            name: Some("Main Window".into()),
            kind: Some(OpeningKind::Window),
            type_id: None,
            placement: None,
            offset_along_axis: Some(1.5),
            sill_height: Some(0.9),
            width: Some(1.2),
            height: Some(1.4),
            flip_facing: Some(true),
            flip_hand: None,
            meta: None,
        };
        let c = compile_intent(&model, &upd_open, "u8", &mut gen).unwrap();
        model = apply_compiled(&model, &c);

        let upd_slab = Intent::UpdateSlab {
            id: "slab:1".into(),
            type_id: Some("asm:2".into()),
            name: Some("Ground Slab Updated".into()),
            kind: Some(SlabKind::Foundation),
            geometry: Some(Region2::Polygon(Polygon2 {
                outer: vec![[0.0, 0.0], [0.0, 5.0], [7.0, 5.0], [7.0, 0.0], [0.0, 0.0]],
                holes: vec![],
            })),
            elevation_offset: Some(-0.05),
            slope: None,
            structural: Some(true),
            meta: None,
        };
        let c = compile_intent(&model, &upd_slab, "u9", &mut gen).unwrap();
        model = apply_compiled(&model, &c);
        let Entity::Slab(slab) = model.entities["slab:1"].as_ref() else {
            panic!("expected Slab");
        };
        let Region2::Polygon(ref sp) = slab.geometry else {
            panic!("expected Polygon");
        };
        assert_eq!(sp.outer.len(), 4);
        assert!(ring_signed_area(&sp.outer) > 0.0);

        let upd_space = Intent::UpdateSpace {
            id: "space:1".into(),
            name: Some("Great Room".into()),
            function: Some(SpaceFunction::Office),
            number: Some(Some("101-A".into())),
            geometry: Some(rect_region(0.2, 0.2, 6.8, 4.8)),
            base_offset: Some(0.0),
            height: Some(3.0),
            unheated: Some(true),
            meta: None,
        };
        let c = compile_intent(&model, &upd_space, "u10", &mut gen).unwrap();
        let _model = apply_compiled(&model, &c);
    }

    #[test]
    fn batch_ref_error_cases() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let dup_ref = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$m".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "M1".into(),
                        category: MaterialCategory::Brick,
                        color: "#AA4422".into(),
                        opacity: 1.0,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$m".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "M2".into(),
                        category: MaterialCategory::Brick,
                        color: "#BB4422".into(),
                        opacity: 1.0,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
            ],
        };
        assert_eq!(
            compile_intent(&model, &dup_ref, "e1", &mut gen),
            Err(IntentError::DuplicateRef { alias: "$m".into() })
        );

        let unknown_ref = Intent::CreateAssemblyType {
            id: None,
            name: "Bad".into(),
            usage: AssemblyUsage::Wall,
            layers: vec![MaterialLayer {
                material_id: "$missing".into(),
                thickness: 0.2,
                role: LayerRole::Structure,
            }],
            fire_rating: None,
            acoustic_rw_db: None,
            meta: None,
        };
        assert_eq!(
            compile_intent(&model, &unknown_ref, "e2", &mut gen),
            Err(IntentError::UnknownRef {
                alias: "$missing".into()
            })
        );

        let invalid_alias = Intent::Batch {
            items: vec![BatchItem {
                as_ref: Some("mat_ref".into()),
                intent: Box::new(Intent::CreateMaterial {
                    id: None,
                    name: "M".into(),
                    category: MaterialCategory::Brick,
                    color: "#AA4422".into(),
                    opacity: 1.0,
                    density_kg_m3: None,
                    thermal_conductivity_wmk: None,
                    fire_class: None,
                    strength_grade: None,
                    meta: None,
                }),
            }],
        };
        assert_eq!(
            compile_intent(&model, &invalid_alias, "e3", &mut gen),
            Err(IntentError::InvalidRefAlias {
                alias: "mat_ref".into()
            })
        );

        let bind_delete = Intent::Batch {
            items: vec![BatchItem {
                as_ref: Some("$del".into()),
                intent: Box::new(Intent::DeleteEntity {
                    id: "open:1".into(),
                    cascade: true,
                }),
            }],
        };
        assert!(matches!(
            compile_intent(&model, &bind_delete, "e4", &mut gen),
            Err(IntentError::CannotBindRef { .. })
        ));

        let bind_chain = Intent::Batch {
            items: vec![BatchItem {
                as_ref: Some("$chain".into()),
                intent: Box::new(Intent::CreateWallChain {
                    storey_id: "storey:1".into(),
                    type_id: "asm:1".into(),
                    name_prefix: "W".into(),
                    points: vec![[0.0, 0.0], [5.0, 0.0]],
                    closed: false,
                    base_offset: 0.0,
                    span: None,
                    height: None,
                    alignment: WallAlignment::Center,
                    structural: false,
                    room_bounding: true,
                    join_policy: JoinPolicy::Auto,
                }),
            }],
        };
        assert!(matches!(
            compile_intent(&model, &bind_chain, "e5", &mut gen),
            Err(IntentError::CannotBindRef { .. })
        ));

        let bind_batch = Intent::Batch {
            items: vec![BatchItem {
                as_ref: Some("$sub".into()),
                intent: Box::new(Intent::Batch { items: vec![] }),
            }],
        };
        assert!(matches!(
            compile_intent(&model, &bind_batch, "e6", &mut gen),
            Err(IntentError::CannotBindRef { .. })
        ));
    }

    #[test]
    fn create_wall_chain_open_and_closed() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let open_chain = Intent::CreateWallChain {
            storey_id: "storey:1".into(),
            type_id: "asm:1".into(),
            name_prefix: "Partition".into(),
            points: vec![[0.0, 1.0], [2.0, 1.0], [2.0, 3.0]],
            closed: false,
            base_offset: 0.0,
            span: None,
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: JoinPolicy::Auto,
        };
        let compiled_open = compile_intent(&model, &open_chain, "wc1", &mut gen).unwrap();
        assert_eq!(compiled_open.created_ids.len(), 2);
        let m1 = apply_compiled(&model, &compiled_open);
        assert_eq!(
            m1.entities[&compiled_open.created_ids[0]].name(),
            "Partition 1"
        );
        assert_eq!(
            m1.entities[&compiled_open.created_ids[1]].name(),
            "Partition 2"
        );

        let closed_chain = Intent::CreateWallChain {
            storey_id: "storey:1".into(),
            type_id: "asm:1".into(),
            name_prefix: "Perimeter".into(),
            points: vec![[0.0, 0.0], [8.0, 0.0], [8.0, 6.0], [0.0, 6.0]],
            closed: true,
            base_offset: 0.0,
            span: None,
            height: Some(2.8),
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: JoinPolicy::Auto,
        };
        let compiled_closed = compile_intent(&model, &closed_chain, "wc2", &mut gen).unwrap();
        assert_eq!(compiled_closed.created_ids.len(), 4);
        let _m2 = apply_compiled(&model, &compiled_closed);

        let bad_closed = Intent::CreateWallChain {
            storey_id: "storey:1".into(),
            type_id: "asm:1".into(),
            name_prefix: "Bad".into(),
            points: vec![[0.0, 0.0], [5.0, 0.0]],
            closed: true,
            base_offset: 0.0,
            span: None,
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: JoinPolicy::Auto,
        };
        assert!(matches!(
            compile_intent(&model, &bad_closed, "wc3", &mut gen),
            Err(IntentError::InvalidInput { .. })
        ));
    }

    #[test]
    fn normalize_region2_handles_polygon_and_curved_loops() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let intent = Intent::CreateSlab {
            id: None,
            storey_id: "storey:1".into(),
            type_id: "asm:2".into(),
            name: "Slab With Shaft".into(),
            kind: SlabKind::Floor,
            geometry: Region2::Polygon(Polygon2 {
                outer: vec![
                    [0.0, 0.0],
                    [0.0, 10.0],
                    [10.0, 10.0],
                    [10.0, 0.0],
                    [0.0, 0.0],
                ],
                holes: vec![vec![
                    [2.0, 2.0],
                    [4.0, 2.0],
                    [4.0, 4.0],
                    [2.0, 4.0],
                    [2.0, 2.0],
                ]],
            }),
            elevation_offset: 0.0,
            slope: None,
            structural: true,
            meta: None,
        };

        let compiled = compile_intent(&model, &intent, "slab-norm", &mut gen).unwrap();
        let next = apply_compiled(&model, &compiled);
        let slab_id = &compiled.created_ids[0];
        let Entity::Slab(slab) = next.entities[slab_id].as_ref() else {
            panic!("expected Slab");
        };
        let Region2::Polygon(ref sp) = slab.geometry else {
            panic!("expected Polygon");
        };
        assert_eq!(sp.outer.len(), 4);
        assert!(ring_signed_area(&sp.outer) > 0.0);
        assert_eq!(sp.holes.len(), 1);
        assert_eq!(sp.holes[0].len(), 4);
        assert!(ring_signed_area(&sp.holes[0]) < 0.0);

        // Curved CW loop -> reversed to CCW
        let cw_curved = Region2::Curved(CurveLoop2 {
            outer: vec![
                Curve2::Arc {
                    start: [0.0, 0.0],
                    end: [4.0, 0.0],
                    bulge: -1.0,
                },
                Curve2::Arc {
                    start: [4.0, 0.0],
                    end: [0.0, 0.0],
                    bulge: -1.0,
                },
            ],
            holes: vec![],
        });
        let norm_curved = normalize_region2(cw_curved);
        let poly = norm_curved.to_polygon(0.01);
        assert!(ring_signed_area(&poly.outer) > 0.0);
    }

    #[test]
    fn delete_entity_cascade_non_cascade_in_use_and_root() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        assert_eq!(
            compile_intent(
                &model,
                &Intent::DeleteEntity {
                    id: "site:main".into(),
                    cascade: true,
                },
                "d1",
                &mut gen,
            ),
            Err(IntentError::CannotDeleteRoot {
                id: "site:main".into()
            })
        );

        assert_eq!(
            compile_intent(
                &model,
                &Intent::DeleteEntity {
                    id: "wall:1".into(),
                    cascade: false,
                },
                "d2",
                &mut gen,
            ),
            Err(IntentError::HasChildren {
                id: "wall:1".into(),
                child_count: 1,
            })
        );

        let del_wall = compile_intent(
            &model,
            &Intent::DeleteEntity {
                id: "wall:1".into(),
                cascade: true,
            },
            "d3",
            &mut gen,
        )
        .unwrap();
        assert_eq!(del_wall.deleted_ids, vec!["open:1", "wall:1"]);
        let _m_after_wall = apply_compiled(&model, &del_wall);

        assert!(matches!(
            compile_intent(
                &model,
                &Intent::DeleteEntity {
                    id: "mat:1".into(),
                    cascade: true,
                },
                "d4",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));

        assert!(matches!(
            compile_intent(
                &model,
                &Intent::DeleteEntity {
                    id: "asm:1".into(),
                    cascade: true,
                },
                "d5",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));

        let batch_del = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::DeleteEntity {
                        id: "wall:1".into(),
                        cascade: true,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::DeleteEntity {
                        id: "asm:1".into(),
                        cascade: true,
                    }),
                },
            ],
        };
        let compiled_batch_del = compile_intent(&model, &batch_del, "d6", &mut gen).unwrap();
        assert_eq!(
            compiled_batch_del.deleted_ids,
            vec!["asm:1", "open:1", "wall:1"]
        );
        let _m = apply_compiled(&model, &compiled_batch_del);
    }

    #[test]
    fn explicit_id_validation_and_duplicate_rejection() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let dup = Intent::CreateMaterial {
            id: Some("mat:1".into()),
            name: "Dup".into(),
            category: MaterialCategory::Other,
            color: "#112233".into(),
            opacity: 1.0,
            density_kg_m3: None,
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: None,
            meta: None,
        };
        assert_eq!(
            compile_intent(&model, &dup, "x1", &mut gen),
            Err(IntentError::DuplicateEntityId { id: "mat:1".into() })
        );

        let bad_id = Intent::CreateMaterial {
            id: Some("$not_allowed".into()),
            name: "Bad".into(),
            category: MaterialCategory::Other,
            color: "#112233".into(),
            opacity: 1.0,
            density_kg_m3: None,
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: None,
            meta: None,
        };
        assert!(matches!(
            compile_intent(&model, &bad_id, "x2", &mut gen),
            Err(IntentError::InvalidInput { .. })
        ));
    }

    #[test]
    fn all_15_new_t1_entities_crud_and_refs() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let batch = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$steel".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "Steel".into(),
                        category: MaterialCategory::Steel,
                        color: "#607080".into(),
                        opacity: 1.0,
                        density_kg_m3: Some(7850.0),
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: Some("S355".into()),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$roof_asm".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Roof 300".into(),
                        usage: AssemblyUsage::Roof,
                        layers: vec![MaterialLayer {
                            material_id: "mat:1".into(),
                            thickness: 0.3,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$cover_asm".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Glazing".into(),
                        usage: AssemblyUsage::Covering,
                        layers: vec![MaterialLayer {
                            material_id: "$steel".into(),
                            thickness: 0.04,
                            role: LayerRole::Cladding,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$prof_col".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "Col 400".into(),
                        usage: ProfileUsage::Structural,
                        profile: Profile2::Rect {
                            width: 0.4,
                            height: 0.4,
                        },
                        material_id: "mat:1".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$prof_mull".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "Mullion".into(),
                        usage: ProfileUsage::Mullion,
                        profile: Profile2::HollowRect {
                            width: 0.06,
                            height: 0.12,
                            wall_thickness: 0.004,
                        },
                        material_id: "$steel".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$prof_rail".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "Handrail".into(),
                        usage: ProfileUsage::Railing,
                        profile: Profile2::Circle { radius: 0.025 },
                        material_id: "$steel".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$otype".into()),
                    intent: Box::new(Intent::CreateOpeningType {
                        id: None,
                        name: "Door 900".into(),
                        kind: OpeningKind::Door,
                        default_width: 0.9,
                        default_height: 2.1,
                        default_sill: 0.0,
                        operation: OpeningOperation::SingleSwing,
                        frame_material_id: Some("$steel".into()),
                        panel_material_id: None,
                        family_type_id: None,
                        fire_rating: Some("EI-30".into()),
                        u_value_wm2k: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$cwtype".into()),
                    intent: Box::new(Intent::CreateCurtainWallType {
                        id: None,
                        name: "CW Standard".into(),
                        u_grid: GridLayoutRule::FixedDistance { spacing: 1.5 },
                        v_grid: GridLayoutRule::FixedCount { count: 2 },
                        mullion_profile_id: "$prof_mull".into(),
                        transom_profile_id: "$prof_mull".into(),
                        panel_assembly_id: "$cover_asm".into(),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$sttype".into()),
                    intent: Box::new(Intent::CreateStairType {
                        id: None,
                        name: "Mono Stair".into(),
                        construction: StairConstruction::Monolithic,
                        min_tread: 0.28,
                        max_riser: 0.18,
                        waist_thickness: 0.18,
                        material_id: "mat:1".into(),
                        default_railing_profile_id: Some("$prof_rail".into()),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$sec".into()),
                    intent: Box::new(Intent::CreateSection {
                        id: None,
                        building_id: "bldg:1".into(),
                        name: "Section 1".into(),
                        placement: Placement2 {
                            position: [20.0, 0.0, 0.0],
                            rotation_z: 0.0,
                        },
                        section_code: Some("S1".into()),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$sec_s1".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        building_id: None,
                        section_id: Some("$sec".into()),
                        name: "Sec L1".into(),
                        elevation: 0.0,
                        height: 3.0,
                        kind: StoreyKind::Ground,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$sec_s2".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        building_id: None,
                        section_id: Some("$sec".into()),
                        name: "Sec L2".into(),
                        elevation: 3.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$zone".into()),
                    intent: Box::new(Intent::CreateZone {
                        id: None,
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Apt 1".into(),
                        kind: ZoneKind::Apartment,
                        space_ids: vec!["space:1".into()],
                        unit_code: Some("A1".into()),
                        color: Some("#ffeeaa".into()),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$shaft".into()),
                    intent: Box::new(Intent::CreateShaft {
                        id: None,
                        parent_id: None,
                        building_id: None,
                        section_id: Some("$sec".into()),
                        name: "Shaft 1".into(),
                        geometry: rect_region(6.0, 1.0, 8.0, 3.0),
                        base_storey_id: "$sec_s1".into(),
                        base_offset: -0.2,
                        top_storey_id: "$sec_s2".into(),
                        top_offset: 3.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$roof".into()),
                    intent: Box::new(Intent::CreateRoof {
                        id: None,
                        storey_id: "$sec_s2".into(),
                        type_id: "$roof_asm".into(),
                        name: "Main Roof".into(),
                        elevation_offset: 3.0,
                        form: RoofForm::Footprint {
                            geometry: rect_region(0.0, 0.0, 10.0, 8.0),
                            default_slope_rad: 0.35,
                            default_overhang: 0.5,
                            edge_overrides: vec![],
                        },
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$cw".into()),
                    intent: Box::new(Intent::CreateCurtainWall {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "$cwtype".into(),
                        name: "CW 1".into(),
                        curve: Curve2::Arc {
                            start: [10.0, 0.0],
                            end: [10.0, 6.0],
                            bulge: 0.25,
                        },
                        base_offset: 0.0,
                        span: Some(VerticalSpan::ToStorey {
                            top_storey_id: "$sec_s2".into(),
                            top_offset: 0.0,
                        }),
                        height: None,
                        overrides: CurtainOverrides::default(),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$stair".into()),
                    intent: Box::new(Intent::CreateStair {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "$sttype".into(),
                        name: "Stair 1".into(),
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        parts: vec![StairPart::Flight {
                            path: Curve2::line([1.0, 1.0], [5.8, 1.0]),
                            width: 1.2,
                            riser_count: 17,
                            start_z: 0.0,
                            end_z: 3.0,
                        }],
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ramp".into()),
                    intent: Box::new(Intent::CreateRamp {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "asm:2".into(),
                        name: "Ramp 1".into(),
                        base_offset: -0.4,
                        parts: vec![RampPart::Run {
                            path: Curve2::line([0.0, -2.0], [6.0, -2.0]),
                            width: 1.2,
                            start_z: -0.4,
                            end_z: 0.0,
                        }],
                        max_allowed_slope: Some(0.08),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$rail".into()),
                    intent: Box::new(Intent::CreateRailing {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "$prof_rail".into(),
                        name: "Rail 1".into(),
                        height: 1.0,
                        source: RailingSource::Hosted {
                            host_id: "$stair".into(),
                            side: WallSide::Left,
                            offset: 0.05,
                        },
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$col".into()),
                    intent: Box::new(Intent::CreateColumn {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "$prof_col".into(),
                        name: "Col 1".into(),
                        base: [0.0, 0.0],
                        top_delta: None,
                        rotation_z: 0.0,
                        base_offset: 0.0,
                        span: Some(VerticalSpan::ToStorey {
                            top_storey_id: "$sec_s2".into(),
                            top_offset: -0.25,
                        }),
                        height: None,
                        structural: true,
                        room_bounding: true,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$mem".into()),
                    intent: Box::new(Intent::CreateMember {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "$prof_col".into(),
                        name: "Beam 1".into(),
                        role: MemberRole::Beam,
                        curve: Curve3::line([0.0, 0.0, 2.75], [6.0, 0.0, 2.75]),
                        roll_rad: 0.0,
                        justify: SectionJustify::Top,
                        start_setback: 0.2,
                        end_setback: 0.2,
                        join_policy: JoinPolicy::Auto,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$foot".into()),
                    intent: Box::new(Intent::CreateFooting {
                        id: None,
                        storey_id: "$sec_s1".into(),
                        type_id: "$prof_col".into(),
                        name: "Pad 1".into(),
                        kind: FootingKind::Pad,
                        elevation_offset: -0.25,
                        geometry: FootingGeometry::Point {
                            at: [0.0, 0.0],
                            rotation_z: 0.0,
                            depth: 0.6,
                        },
                        meta: None,
                    }),
                },
            ],
        };

        let compiled = compile_intent(&model, &batch, "t1-crud", &mut gen).unwrap();
        assert_eq!(compiled.created_ids.len(), 22);
        let m1 = apply_compiled(&model, &compiled);

        // Deleting $sec_s2 must fail with EntityInUse (referenced by ToStorey cw/col and Shaft)
        assert!(matches!(
            compile_intent(
                &m1,
                &Intent::DeleteEntity {
                    id: compiled.ref_map["$sec_s2"].clone(),
                    cascade: true,
                },
                "del-sec-s2",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));

        // Deleting space:1 must fail with EntityInUse (referenced by Zone)
        assert!(matches!(
            compile_intent(
                &m1,
                &Intent::DeleteEntity {
                    id: "space:1".into(),
                    cascade: true,
                },
                "del-space",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));

        // Deleting $stair must fail with EntityInUse (hosted Railing)
        assert!(matches!(
            compile_intent(
                &m1,
                &Intent::DeleteEntity {
                    id: compiled.ref_map["$stair"].clone(),
                    cascade: true,
                },
                "del-stair",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));
    }

    #[test]
    fn smart_intents_resize_grid_room_slab_opening_and_detect_spaces() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        // Add storey:2 + curved grid + horizontal grid + ToStorey wall + door
        let setup = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$s2".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: Some("storey:2".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Level 2".into(),
                        elevation: 3.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$s3".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: Some("storey:3".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Level 3".into(),
                        elevation: 6.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ga".into()),
                    intent: Box::new(Intent::CreateGridAxis {
                        id: Some("grid:h".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "1".into(),
                        curve: Some(Curve2::line([-2.0, 5.0], [10.0, 5.0])),
                        start: None,
                        end: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$garc".into()),
                    intent: Box::new(Intent::CreateGridAxis {
                        id: Some("grid:arc".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Arc".into(),
                        curve: Some(Curve2::Arc {
                            start: [0.0, 8.0],
                            end: [8.0, 8.0],
                            bulge: 0.4,
                        }),
                        start: None,
                        end: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$prof_col".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: Some("prof:c1".into()),
                        name: "Col 300".into(),
                        usage: ProfileUsage::Structural,
                        profile: Profile2::Rect {
                            width: 0.3,
                            height: 0.3,
                        },
                        material_id: "mat:1".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$span_wall".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: Some("wall:span".into()),
                        storey_id: "storey:1".into(),
                        type_id: "asm:1".into(),
                        name: "Span Wall".into(),
                        curve: Some(Curve2::line([0.0, 12.0], [6.0, 12.0])),
                        start: None,
                        end: None,
                        base_offset: 0.0,
                        span: Some(VerticalSpan::ToStorey {
                            top_storey_id: "$s2".into(),
                            top_offset: 0.0,
                        }),
                        height: None,
                        alignment: WallAlignment::Center,
                        structural: true,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateOpening {
                        id: Some("open:span_door".into()),
                        host_id: Some("$span_wall".into()),
                        wall_id: None,
                        name: "Tall Door".into(),
                        kind: OpeningKind::Door,
                        type_id: None,
                        placement: Some(OpeningPlacement::Wall {
                            offset_along_axis: 1.0,
                            sill_height: 0.0,
                            width: 1.0,
                            height: 2.2,
                        }),
                        offset_along_axis: None,
                        sill_height: None,
                        width: None,
                        height: None,
                        flip_facing: false,
                        flip_hand: false,
                        meta: None,
                    }),
                },
            ],
        };
        let m1 = apply_compiled(
            &model,
            &compile_intent(&model, &setup, "s1", &mut gen).unwrap(),
        );

        // 1. ResizeStorey strict lowering storey:2 to 1.8m -> ValidationFailed (OpeningOutOfBounds)
        let bad_resize = Intent::ResizeStorey {
            storey_id: "storey:2".into(),
            new_elevation: Some(1.8),
            new_height: None,
            mode: ResizeStoreyMode::Strict,
        };
        assert!(matches!(
            compile_intent(&m1, &bad_resize, "rs-bad", &mut gen),
            Err(IntentError::ValidationFailed(_))
        ));

        // 2. ResizeStorey cascadeAbove on storey:1 (+0.5m height) shifts storey:2 & storey:3 by +0.5m
        let cascade = Intent::ResizeStorey {
            storey_id: "storey:1".into(),
            new_elevation: None,
            new_height: Some(3.5),
            mode: ResizeStoreyMode::CascadeAbove,
        };
        let m2 = apply_compiled(
            &m1,
            &compile_intent(&m1, &cascade, "rs-casc", &mut gen).unwrap(),
        );
        let Entity::Storey(st2) = m2.entities["storey:2"].as_ref() else {
            panic!();
        };
        let Entity::Storey(st3) = m2.entities["storey:3"].as_ref() else {
            panic!();
        };
        assert!((st2.elevation - 3.5).abs() < 1e-9);
        assert!((st3.elevation - 6.5).abs() < 1e-9);

        // 3. CreateWallAlongGrid on curved grid:arc
        let wall_arc = Intent::CreateWallAlongGrid {
            id: Some("wall:along_arc".into()),
            storey_id: "storey:1".into(),
            grid_id: "grid:arc".into(),
            type_id: "asm:1".into(),
            name: None,
            start_t: 0.25,
            end_t: 0.75,
            base_offset: 0.0,
            span: None,
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: JoinPolicy::Auto,
            slant_rad: 0.0,
            meta: None,
        };
        let m3 = apply_compiled(
            &m2,
            &compile_intent(&m2, &wall_arc, "wag", &mut gen).unwrap(),
        );
        assert!(matches!(
            m3.entities["wall:along_arc"].as_ref(),
            Entity::Wall(w) if matches!(w.curve, Curve2::Arc { .. })
        ));

        // 4. CreateColumnAtGrid: Line x Line (grid:1 & grid:h -> [0.0, 5.0]) and Line x Arc
        let col_ll = Intent::CreateColumnAtGrid {
            id: Some("col:ll".into()),
            storey_id: "storey:1".into(),
            grid_a_id: "grid:1".into(),
            grid_b_id: "grid:h".into(),
            type_id: "prof:c1".into(),
            name: None,
            base_offset: 0.0,
            span: None,
            height: None,
            rotation_z: 0.0,
            structural: true,
            room_bounding: true,
            meta: None,
        };
        let m4 = apply_compiled(&m3, &compile_intent(&m3, &col_ll, "cll", &mut gen).unwrap());
        let Entity::Column(c_ll) = m4.entities["col:ll"].as_ref() else {
            panic!();
        };
        assert!((c_ll.base[0] - 0.0).abs() < 1e-6);
        assert!((c_ll.base[1] - 5.0).abs() < 1e-6);

        let col_la = Intent::CreateColumnAtGrid {
            id: Some("col:la".into()),
            storey_id: "storey:1".into(),
            grid_a_id: "grid:1".into(),
            grid_b_id: "grid:arc".into(),
            type_id: "prof:c1".into(),
            name: None,
            base_offset: 0.0,
            span: None,
            height: None,
            rotation_z: 0.0,
            structural: true,
            room_bounding: true,
            meta: None,
        };
        let m5 = apply_compiled(&m4, &compile_intent(&m4, &col_la, "cla", &mut gen).unwrap());
        let Entity::Column(c_la) = m5.entities["col:la"].as_ref() else {
            panic!();
        };
        assert!((c_la.base[0] - 0.0).abs() < 1e-4);
        assert!((c_la.base[1] - 8.0).abs() < 1e-4);

        // 5. CutOpeningInSlab
        let cut_slab = Intent::CutOpeningInSlab {
            id: Some("open:slab_hole".into()),
            slab_id: "slab:1".into(),
            name: Some("Stairwell".into()),
            geometry: rect_region(1.0, 1.0, 2.5, 2.5),
            kind: OpeningKind::Void,
            type_id: None,
            meta: None,
        };
        let m6 = apply_compiled(
            &m5,
            &compile_intent(&m5, &cut_slab, "cos", &mut gen).unwrap(),
        );
        assert!(matches!(
            m6.entities["open:slab_hole"].as_ref(),
            Entity::Opening(o) if matches!(o.placement, OpeningPlacement::Planar { .. })
        ));

        // 6. CreateRoomWithWalls on storey:2
        let room_intent = Intent::CreateRoomWithWalls {
            storey_id: "storey:2".into(),
            polygon: Polygon2 {
                outer: vec![[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0], [0.0, 0.0]],
                holes: vec![],
            },
            wall_type_id: "asm:1".into(),
            base_offset: 0.0,
            span: None,
            height: None,
            alignment: WallAlignment::Center,
            space_name: "Bedroom".into(),
            space_function: SpaceFunction::Bedroom,
            space_number: Some("201".into()),
            unheated: false,
            wall_name_prefix: None,
        };
        let compiled_room = compile_intent(&m6, &room_intent, "crww", &mut gen).unwrap();
        assert_eq!(compiled_room.created_ids.len(), 5); // 4 walls + 1 space
        let m7 = apply_compiled(&m6, &compiled_room);

        let room_id = compiled_room
            .created_ids
            .iter()
            .find(|id| matches!(m7.entities[*id].as_ref(), Entity::Space(_)))
            .unwrap();
        let bind = Intent::BindSpaceWalls {
            id: room_id.clone(),
            enabled: true,
        };
        let bound = apply_compiled(&m7, &compile_intent(&m7, &bind, "bind", &mut gen).unwrap());
        let Entity::Space(room) = bound.entities[room_id].as_ref() else {
            panic!()
        };
        assert_eq!(room.boundary_walls.len(), 4);
        let move_wall = |x: f64| -> Intent {
            serde_json::from_value(serde_json::json!({
                "type":"updateWall","id":room.boundary_walls[1].wall_id,
                "curve":{"kind":"line","start":[x,0.],"end":[x,4.]}
            }))
            .unwrap()
        };
        let moved = compile_intent(&bound, &move_wall(4.), "move", &mut gen).unwrap();
        assert_eq!(moved.updated_ids.len(), 2);
        let projected = apply_compiled(&bound, &moved);
        let Entity::Space(resized) = projected.entities[room_id].as_ref() else {
            panic!()
        };
        assert_eq!(resized.geometry.area(), 16.);
        assert_eq!(resized.number, room.number);
        assert!(compile_intent(&bound, &move_wall(8.), "gap", &mut gen).is_err());
        let manual = compile_intent(&m7, &move_wall(4.), "manual", &mut gen).unwrap();
        assert_eq!(manual.updated_ids.len(), 1);
        assert!(validate_model(&{
            let mut raw = bound.clone();
            let id = &room.boundary_walls[1].wall_id;
            raw.entities
                .insert(id.clone(), projected.entities[id].clone());
            raw
        })
        .is_err());

        // 7. DetectSpacesFromWalls on storey:3 (4 walls forming a closed 6x4 box)
        let walls_s3 = Intent::CreateWallChain {
            storey_id: "storey:3".into(),
            type_id: "asm:1".into(),
            name_prefix: "S3W".into(),
            points: vec![[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0]],
            closed: true,
            base_offset: 0.0,
            span: None,
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: JoinPolicy::Auto,
        };
        let m8 = apply_compiled(
            &m7,
            &compile_intent(&m7, &walls_s3, "ws3", &mut gen).unwrap(),
        );
        let detect = Intent::DetectSpacesFromWalls {
            storey_id: "storey:3".into(),
            default_function: SpaceFunction::Office,
            height: None,
        };
        let det_comp = compile_intent(&m8, &detect, "det", &mut gen).unwrap();
        assert_eq!(det_comp.created_ids.len(), 1);
        let m9 = apply_compiled(&m8, &det_comp);
        let Entity::Space(det_sp) = m9.entities[&det_comp.created_ids[0]].as_ref() else {
            panic!();
        };
        assert!((det_sp.geometry.area() - 24.0).abs() < 1e-6);
    }

    #[test]
    fn check_model_triggers_every_t0_and_t1_diagnostic_code() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let batch = Intent::Batch {
            items: vec![
                // UNUSED_MATERIAL
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMaterial {
                        id: Some("mat:unused".into()),
                        name: "Unused Glass".into(),
                        category: MaterialCategory::Glass,
                        color: "#88CCEE".into(),
                        opacity: 0.4,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                // UNUSED_TYPE
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: Some("asm:unused".into()),
                        name: "Unused WT".into(),
                        usage: AssemblyUsage::Wall,
                        layers: vec![MaterialLayer {
                            material_id: "mat:1".into(),
                            thickness: 0.15,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                // EMPTY_STOREY
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateStorey {
                        id: Some("storey:empty".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Empty Level".into(),
                        elevation: 3.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                // WALL_EXCEEDS_STOREY_HEIGHT + WALL_BELOW_STOREY
                BatchItem {
                    as_ref: Some("$tall_wall".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: Some("wall:tall".into()),
                        storey_id: "storey:1".into(),
                        type_id: "asm:1".into(),
                        name: "Tall Wall".into(),
                        curve: None,
                        start: Some([0.0, 4.0]),
                        end: Some([6.0, 4.0]),
                        base_offset: -0.2,
                        span: None,
                        height: Some(3.8),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                // OPENING_NEAR_WALL_EDGE
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateOpening {
                        id: Some("open:near".into()),
                        host_id: Some("$tall_wall".into()),
                        wall_id: None,
                        name: "Near Edge Window".into(),
                        kind: OpeningKind::Window,
                        type_id: None,
                        placement: None,
                        offset_along_axis: Some(0.03),
                        sill_height: Some(1.0),
                        width: Some(1.0),
                        height: Some(1.2),
                        flip_facing: false,
                        flip_hand: false,
                        meta: None,
                    }),
                },
                // SPACE_EXCEEDS_STOREY_HEIGHT + OVERLAPPING_SPACES
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateSpace {
                        id: Some("space:overlap".into()),
                        storey_id: "storey:1".into(),
                        name: "Overlapping Space".into(),
                        function: SpaceFunction::Kitchen,
                        number: None,
                        geometry: rect_region(2.0, 1.0, 5.0, 3.0),
                        base_offset: 0.0,
                        height: Some(3.5),
                        unheated: false,
                        meta: None,
                    }),
                },
                // StairType + bad Stair (triggers BLONDEL, RISER_EXCEEDS_TYPE, TREAD_BELOW_TYPE)
                BatchItem {
                    as_ref: Some("$sttype".into()),
                    intent: Box::new(Intent::CreateStairType {
                        id: Some("sttype:strict".into()),
                        name: "Strict Stair".into(),
                        construction: StairConstruction::Monolithic,
                        min_tread: 0.30,
                        max_riser: 0.17,
                        waist_thickness: 0.18,
                        material_id: "mat:1".into(),
                        default_railing_profile_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateStair {
                        id: Some("stair:bad".into()),
                        storey_id: "storey:1".into(),
                        type_id: "$sttype".into(),
                        name: "Steep Stair".into(),
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        parts: vec![StairPart::Flight {
                            // 12 risers over 3.0m -> rise = 0.25 (> 0.17)
                            // length = 2.2m / 11 treads -> tread = 0.20 (< 0.30), Blondel = 0.70 (> 0.66)
                            path: Curve2::line([1.0, 6.0], [3.2, 6.0]),
                            width: 1.0,
                            riser_count: 12,
                            start_z: 0.0,
                            end_z: 3.0,
                        }],
                        meta: None,
                    }),
                },
                // Steep Ramp (triggers RAMP_EXCEEDS_MAX_SLOPE)
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateRamp {
                        id: Some("ramp:steep".into()),
                        storey_id: "storey:1".into(),
                        type_id: "asm:2".into(),
                        name: "Steep Ramp".into(),
                        base_offset: 0.0,
                        parts: vec![RampPart::Run {
                            path: Curve2::line([0.0, -3.0], [4.0, -3.0]),
                            width: 1.2,
                            start_z: 0.0,
                            end_z: 0.6, // slope 0.15 > 0.08
                        }],
                        max_allowed_slope: Some(0.08),
                        meta: None,
                    }),
                },
                // Column clashing with wall:1 (triggers COLUMN_WALL_CLASH)
                BatchItem {
                    as_ref: Some("$col_prof".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: Some("prof:col_clash".into()),
                        name: "Col 400".into(),
                        usage: ProfileUsage::Structural,
                        profile: Profile2::Rect {
                            width: 0.4,
                            height: 0.4,
                        },
                        material_id: "mat:1".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateColumn {
                        id: Some("col:clash".into()),
                        storey_id: "storey:1".into(),
                        type_id: "$col_prof".into(),
                        name: "Clashing Col".into(),
                        base: [3.0, 0.0],
                        top_delta: None,
                        rotation_z: 0.0,
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        structural: true,
                        room_bounding: true,
                        meta: None,
                    }),
                },
            ],
        };

        let compiled = compile_intent(&model, &batch, "diag-tx", &mut gen).unwrap();
        let next = apply_compiled(&model, &compiled);
        let diags = check_model(&next);
        let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();

        for expected_code in [
            "WALL_EXCEEDS_STOREY_HEIGHT",
            "WALL_BELOW_STOREY",
            "SPACE_EXCEEDS_STOREY_HEIGHT",
            "OPENING_NEAR_WALL_EDGE",
            "OVERLAPPING_SPACES",
            "UNUSED_MATERIAL",
            "UNUSED_TYPE",
            "EMPTY_STOREY",
            "STAIR_BLONDEL_OUT_OF_RANGE",
            "STAIR_RISER_EXCEEDS_TYPE",
            "STAIR_TREAD_BELOW_TYPE",
            "RAMP_EXCEEDS_MAX_SLOPE",
            "COLUMN_WALL_CLASH",
        ] {
            assert!(
                codes.contains(&expected_code),
                "missing diagnostic {expected_code}; got {codes:?}"
            );
        }

        assert_eq!(diags, check_model(&next));
    }

    #[test]
    fn room_checks_respect_holes_levels_and_reuse_after_demolition() {
        use std::sync::Arc;
        let mut model = seed_full_model();
        let Entity::Space(mut a) = model.entities["space:1"].as_ref().clone() else {
            panic!()
        };
        let mut b = a.clone();
        b.id = "space:2".into();
        b.number = Some(" 101 ".into());
        b.geometry = rect_region(5.5, 0.2, 8.0, 3.8);
        let check = |model: &mut BimboModel,
                     a: &bimbo_schema::SpaceEntity,
                     b: &bimbo_schema::SpaceEntity| {
            for room in [a, b] {
                model
                    .entities
                    .insert(room.id.clone(), Arc::new(Entity::Space(room.clone())));
            }
            validate_model(model).unwrap();
            check_model(model)
                .into_iter()
                .filter(|d| d.code == "DUPLICATE_SPACE_NUMBER" || d.code == "OVERLAPPING_SPACES")
                .map(|d| d.code)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            check(&mut model, &a, &b),
            ["DUPLICATE_SPACE_NUMBER", "OVERLAPPING_SPACES"]
        );
        b.base_offset = a.height;
        assert_eq!(check(&mut model, &a, &b), ["DUPLICATE_SPACE_NUMBER"]);
        b.base_offset = 0.0;
        if let Region2::Polygon(poly) = &mut a.geometry {
            poly.holes
                .push(vec![[1., 1.], [1., 2.], [2., 2.], [2., 1.]]);
        }
        b.geometry = rect_region(1., 1., 2., 2.);
        assert_eq!(check(&mut model, &a, &b), ["DUPLICATE_SPACE_NUMBER"]);
        b.geometry = a.geometry.clone();
        for (id, order) in [("before", 1), ("after", 2)] {
            model.entities.insert(
                id.into(),
                Arc::new(Entity::Phase(bimbo_schema::PhaseEntity {
                    id: id.into(),
                    name: id.into(),
                    parent: Some("site:main".into()),
                    order,
                    meta: EntityMeta::default(),
                    kind: bimbo_schema::PhaseKind::Stage,
                })),
            );
        }
        a.meta.phase = Some(bimbo_schema::PhaseSpan {
            created_phase_id: "before".into(),
            demolished_phase_id: Some("after".into()),
        });
        b.meta.phase = Some(bimbo_schema::PhaseSpan {
            created_phase_id: "after".into(),
            demolished_phase_id: None,
        });
        assert!(check(&mut model, &a, &b).is_empty());
    }

    #[test]
    fn touching_spaces_do_not_trigger_overlap_diagnostic() {
        let model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let adjacent = Intent::CreateSpace {
            id: Some("space:adj".into()),
            storey_id: "storey:1".into(),
            name: "Adjacent".into(),
            function: SpaceFunction::Corridor,
            number: None,
            geometry: rect_region(5.8, 0.2, 8.0, 3.8),
            base_offset: 0.0,
            height: None,
            unheated: false,
            meta: None,
        };
        let compiled = compile_intent(&model, &adjacent, "adj-tx", &mut gen).unwrap();
        assert!(
            !compiled
                .diagnostics
                .iter()
                .any(|d| d.code == "OVERLAPPING_SPACES"),
            "touching spaces should not trigger OVERLAPPING_SPACES: {:?}",
            compiled.diagnostics
        );
    }

    #[test]
    fn uuid_id_generator_produces_valid_unique_ids() {
        let mut gen = UuidIdGenerator::new();
        let a = gen.next_id("wall");
        let b = gen.next_id("wall");
        assert!(a.starts_with("wall:"));
        assert!(b.starts_with("wall:"));
        assert_ne!(a, b);
        assert!(bimbo_schema::validate_entity_id(&a));
        assert!(bimbo_schema::validate_entity_id(&b));
    }

    #[test]
    fn world_placement_roundtrip_on_update_site() {
        let model = empty_model();
        let mut gen = SequentialIdGenerator::new();
        let wp = WorldPlacement {
            latitude: 51.5,
            longitude: -0.12,
            elevation: 25.0,
            true_north_rad: 0.1,
        };
        let intent = Intent::UpdateSite {
            name: None,
            world: Some(Some(wp)),
            boundary: None,
            meta: None,
        };
        let compiled = compile_intent(&model, &intent, "wp1", &mut gen).unwrap();
        let next = apply_compiled(&model, &compiled);
        assert_eq!(next.root_site().unwrap().world, Some(wp));
    }

    #[test]
    fn family_type_instance_hosting_normalization_and_overlap() {
        let mut model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();
        let sha_glb = "a".repeat(64);

        let batch = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$fmat".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "Chrome".into(),
                        category: MaterialCategory::Steel,
                        color: "#CCCCCC".into(),
                        opacity: 1.0,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_chair".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Office Chair".into(),
                        category: ComponentCategory::Furniture,
                        hosting: HostingMode::Free,
                        shape: ShapeAsset::Primitives {
                            items: vec![
                                SolidPrim::Box {
                                    min: [-0.25, -0.25, 0.0],
                                    max: [0.25, 0.25, 0.9],
                                    material_id: Some("$fmat".into()),
                                },
                                SolidPrim::Cylinder {
                                    base: [0.0, 0.0, 0.0],
                                    radius: 0.05,
                                    height: 0.45,
                                    axis: [0.0, 0.0, 3.0], // non-unit -> auto-normalized
                                    material_id: Some("$fmat".into()),
                                },
                            ],
                        },
                        connectors: vec![ConnectorDef {
                            id: "pwr".into(),
                            position: [0.0, 0.0, 0.1],
                            direction: [3.0, 4.0, 0.0], // non-unit -> [0.6, 0.8, 0.0]
                            domain: MepDomain::Power,
                            flow: FlowDirection::In,
                            profile: Profile2::Circle { radius: 0.02 },
                            rated_specs: None,
                        }],
                        allow_scale_override: true,
                        ifc_class_hint: Some("IfcFurniture".into()),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_door".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Flush Door Mesh".into(),
                        category: ComponentCategory::DoorAssembly,
                        hosting: HostingMode::Opening,
                        shape: ShapeAsset::MeshRef {
                            sha256: sha_glb.clone(),
                            format: MeshFormat::Glb,
                            bbox_min: [-0.45, -0.05, 0.0],
                            bbox_max: [0.45, 0.05, 2.1],
                        },
                        connectors: Vec::new(),
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$otype_fam".into()),
                    intent: Box::new(Intent::CreateOpeningType {
                        id: None,
                        name: "D900 Family".into(),
                        kind: OpeningKind::Door,
                        default_width: 0.9,
                        default_height: 2.1,
                        default_sill: 0.0,
                        operation: OpeningOperation::SingleSwing,
                        frame_material_id: Some("$fmat".into()),
                        panel_material_id: None,
                        family_type_id: Some("$ft_door".into()),
                        fire_rating: None,
                        u_value_wm2k: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_outlet".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Wall Outlet".into(),
                        category: ComponentCategory::Outlet,
                        hosting: HostingMode::WallFace,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Box {
                                min: [-0.04, 0.0, -0.04],
                                max: [0.04, 0.03, 0.04],
                                material_id: Some("$fmat".into()),
                            }],
                        },
                        connectors: Vec::new(),
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_ahu".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Floor AHU".into(),
                        category: ComponentCategory::HvacEquipment,
                        hosting: HostingMode::Surface,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Extrude {
                                region: rect_region(-0.5, -0.4, 0.5, 0.4),
                                z_min: 0.0,
                                z_max: 1.2,
                                material_id: Some("$fmat".into()),
                            }],
                        },
                        connectors: Vec::new(),
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                // Place 2 overlapping Free chairs (non-unit quat auto-normalized!)
                BatchItem {
                    as_ref: Some("$chair1".into()),
                    intent: Box::new(Intent::PlaceFamilyInstance {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_chair".into(),
                        name: "Chair 1".into(),
                        placement: HostPlacement::Free {
                            placement: Placement3 {
                                position: [2.0, 2.0, 0.0],
                                rotation: [0.0, 0.0, 2.0, 2.0], // non-unit -> normalized
                            },
                        },
                        mirrored: false,
                        material_override_id: Some("$fmat".into()),
                        scale: Some([1.0, 1.0, 1.0]),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$chair2".into()),
                    intent: Box::new(Intent::PlaceFamilyInstance {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_chair".into(),
                        name: "Chair 2".into(),
                        placement: HostPlacement::Free {
                            placement: Placement3 {
                                position: [2.1, 2.1, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                            },
                        },
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
                // WallFace outlet & Surface AHU
                BatchItem {
                    as_ref: Some("$outlet1".into()),
                    intent: Box::new(Intent::PlaceOnWallFace {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_outlet".into(),
                        wall_id: "wall:1".into(),
                        name: "Outlet 1".into(),
                        offset_along_curve: 1.5,
                        elevation_from_base: 0.4,
                        side: WallSide::Left,
                        rotation_in_plane: 0.0,
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ahu1".into()),
                    intent: Box::new(Intent::PlaceOnSurface {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_ahu".into(),
                        host_id: "slab:1".into(),
                        name: "AHU 1".into(),
                        xy: [4.0, 3.0],
                        z_offset: 0.0,
                        rotation_z: 0.0,
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
            ],
        };

        let compiled = compile_intent(&model, &batch, "fam-tx", &mut gen).unwrap();
        model = apply_compiled(&model, &compiled);

        // Auto-normalization verified
        let ft_id = &compiled.ref_map["$ft_chair"];
        let Entity::FamilyType(ft) = model.entities[ft_id].as_ref() else {
            panic!("expected FamilyType");
        };
        assert!((ft.connectors[0].direction[0] - 0.6).abs() < 1e-6);
        assert!((ft.connectors[0].direction[1] - 0.8).abs() < 1e-6);
        if let ShapeAsset::Primitives { items } = &ft.shape {
            if let SolidPrim::Cylinder { axis, .. } = &items[1] {
                assert!((axis[2] - 1.0).abs() < 1e-6);
            }
        }
        let chair1_id = &compiled.ref_map["$chair1"];
        let Entity::FamilyInstance(fi1) = model.entities[chair1_id].as_ref() else {
            panic!("expected FamilyInstance");
        };
        if let HostPlacement::Free { placement } = fi1.placement {
            assert!((bimbo_schema::quat_norm(placement.rotation) - 1.0).abs() < 1e-6);
        }

        // INSTANCE_OVERLAP diagnostic fires on the two overlapping chairs
        assert!(
            compiled
                .diagnostics
                .iter()
                .any(|d| d.code == "INSTANCE_OVERLAP"),
            "expected INSTANCE_OVERLAP, got: {:?}",
            compiled.diagnostics
        );

        // Deleting wall:1 is blocked while $outlet1 is hosted on it
        let del_wall = Intent::DeleteEntity {
            id: "wall:1".into(),
            cascade: true,
        };
        assert!(matches!(
            compile_intent(&model, &del_wall, "del-w", &mut gen),
            Err(IntentError::EntityInUse { .. })
        ));

        // UpdateFamilyType & UpdateFamilyInstance work cleanly
        let upd = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::UpdateFamilyType {
                        id: ft_id.clone(),
                        name: Some("Executive Chair".into()),
                        category: None,
                        hosting: None,
                        shape: None,
                        connectors: None,
                        allow_scale_override: None,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::UpdateFamilyInstance {
                        id: chair1_id.clone(),
                        type_id: None,
                        name: Some("Moved Chair".into()),
                        placement: Some(HostPlacement::Free {
                            placement: Placement3 {
                                position: [5.0, 2.0, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                            },
                        }),
                        mirrored: Some(true),
                        material_override_id: Some(None),
                        scale: None,
                        meta: None,
                    }),
                },
            ],
        };
        let upd_c = compile_intent(&model, &upd, "upd-fam", &mut gen).unwrap();
        assert!(
            !upd_c
                .diagnostics
                .iter()
                .any(|d| d.code == "INSTANCE_OVERLAP"),
            "moving Chair 1 away should clear INSTANCE_OVERLAP"
        );
    }

    #[test]
    fn door_clearance_respects_height_and_hinge() {
        use serde_json::json;
        let base = seed_full_model();
        let check = |x: f64, z: f64, flip: bool| {
            let intent = serde_json::from_value(json!({"type":"batch","items":[
                {"intent":{"type":"updateOpening","id":"open:1","flipHand":flip}},
                {"intent":{"type":"createFamilyType","id":"seat","name":"Chair","category":"furniture","hosting":"free",
                 "shape":{"kind":"primitives","items":[{"kind":"box","min":[0,0,0],"max":[0.12,0.12,0.4]}]}}},
                {"intent":{"type":"placeFamilyInstance","id":"chair","name":"Chair","typeId":"seat","storeyId":"storey:1",
                 "placement":{"mode":"free","placement":{"position":[x,0.9,z],"rotation":[0,0,0,1]}}}}
            ]})).unwrap();
            let result =
                compile_intent(&base, &intent, "swing", &mut SequentialIdGenerator::new()).unwrap();
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "DOOR_SWING_BLOCKED" && d.entity_ids == ["open:1", "chair"])
        };
        assert!(check(1.1, 0., false));
        assert!(!check(1.1, 0., true));
        assert!(!check(1.1, 2.2, false));
        assert!(!check(1.84, 0., false));
    }

    #[test]
    fn attach_mep_port_snaps_existing_end_in_system_frame_and_rejects_bad_bindings() {
        use bimbo_schema::{MepNodeKind, ValidationErrorCode};
        use serde_json::{json, Value};
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

        let base = seed_full_model();
        let setup = json!({"type":"batch","items":[
            {"intent":{"type":"updateBuilding","id":"bldg:1","placement":{"position":[100,200,30],"rotationZ":FRAC_PI_4}}},
            {"intent":{"type":"createSection","buildingId":"bldg:1","id":"wing","name":"Wing",
                "placement":{"position":[10,20,1],"rotationZ":FRAC_PI_2}}},
            {"intent":{"type":"createStorey","sectionId":"wing","id":"upper","name":"Mezzanine","elevation":3,"height":3}},
            {"intent":{"type":"createProfileType","id":"pipe","name":"Pipe","usage":"pipe",
                "materialId":"mat:1","profile":{"kind":"circle","radius":0.05}}},
            {"intent":{"type":"createFamilyType","id":"device","name":"Valve","category":"valve","hosting":"free",
                "shape":{"kind":"primitives","items":[{"kind":"box","min":[0,0,0],"max":[1,1,1]}]},
                "connectors":[{"id":"in","domain":"coldWater","direction":[1,0,0],"position":[1,0,0],
                "profile":{"kind":"circle","radius":0.05}}]}},
            {"as":"$device","intent":{"type":"placeFamilyInstance","id":"valve","typeId":"device","name":"Valve",
                "storeyId":"upper","placement":{"mode":"free","placement":{"position":[2,3,1],"rotation":[0,0,0,1]}}}},
            {"intent":{"type":"createMepSystem","id":"system","name":"Main","parentId":"bldg:1","domain":"coldWater","color":"#0077CC"}},
            {"intent":{"type":"createMepNode","systemId":"system","id":"start","name":"Start","position":[7,5,5]}},
            {"as":"$end","intent":{"type":"createMepNode","systemId":"system","id":"end","name":"Tail","kind":"freeEnd",
                "storeyId":"storey:1","position":[7,22,5],"meta":{"mark":"P-10"}}},
            {"intent":{"type":"createMepSegment","systemId":"system","id":"run","kind":"pipe","typeId":"pipe",
                "startNodeId":"start","endNodeId":"end"}}
        ]});
        let attach = json!({"type":"attachMepPort","nodeId":"end","portRef":{"instanceId":"valve","connectorId":"in"}});
        let compile = |model: &BimboModel, raw: Value| {
            let intent = serde_json::from_value(raw).unwrap();
            compile_intent(model, &intent, "port", &mut SequentialIdGenerator::new())
        };
        let mut batch = setup.clone();
        batch["items"].as_array_mut().unwrap().push(json!({"intent":{
            "type":"attachMepPort","nodeId":"$end","portRef":{"instanceId":"$device","connectorId":"in"}
        }}));
        let attached = apply_compiled(&base, &compile(&base, batch).unwrap());
        let Entity::MepNode(node) = attached.entities["end"].as_ref() else {
            panic!("expected node")
        };
        assert_eq!(node.kind, MepNodeKind::Port);
        assert_eq!(node.storey_id.as_deref(), Some("upper"));
        assert_eq!(node.meta.mark.as_deref(), Some("P-10"));
        assert_eq!(node.port_ref.as_ref().unwrap().instance_id, "valve");
        for (actual, expected) in node.position.iter().zip([7.0, 23.0, 5.0]) {
            assert!((actual - expected).abs() < 1e-8);
        }
        let translate = |stretch| {
            compile(&attached, json!({
            "type":"moveEntity","entityId":"valve","delta":[1,2,3],"stretchConnected":stretch
        })).unwrap()
        };
        let change = translate(true);
        assert_eq!(change.updated_ids, ["end", "valve"]);
        assert!(!change
            .diagnostics
            .iter()
            .any(|d| d.code == "PORT_POSITION_MISMATCH"));
        let moved = apply_compiled(&attached, &change);
        let Entity::MepNode(end) = moved.entities["end"].as_ref() else {
            panic!("expected end")
        };
        for (x, y) in end.position.iter().zip([5., 24., 8.]) {
            assert!((x - y).abs() < 1e-8);
        }
        assert_eq!(translate(false).updated_ids, ["valve"]);
        let before = apply_compiled(&base, &compile(&base, setup).unwrap());
        let change = compile(&before, attach.clone()).unwrap();
        assert_eq!(change.updated_ids, ["end"]);
        assert!(change.created_ids.is_empty() && change.deleted_ids.is_empty());
        assert!(!change
            .diagnostics
            .iter()
            .any(|d| d.code == "PORT_POSITION_MISMATCH"));
        assert!(matches!(
            compile(&attached, attach.clone()),
            Err(IntentError::InvalidInput { .. })
        ));
        let attempt = |prefix: Value| {
            compile(
                &before,
                json!({"type":"batch","items":[
                    {"intent":prefix},{"intent":attach}
                ]}),
            )
        };
        for invalid in [
            json!({"type":"updateMepNode","id":"end","kind":"cap"}),
            json!({"type":"deleteEntity","id":"run","cascade":false}),
            json!({"type":"createMepSegment","systemId":"system","kind":"pipe","typeId":"pipe","startNodeId":"start","endNodeId":"end"}),
            json!({"type":"createMepNode","systemId":"system","name":"Occupied","position":[7,23,5],"portRef":attach["portRef"]}),
            json!({"type":"batch","items":[
                {"intent":{"type":"createMepSystem","name":"Other","id":"other","domain":"coldWater","color":"#77AAFF"}},
                {"intent":{"type":"createMepNode","systemId":"other","name":"Occupied","position":[7,23,5],"portRef":attach["portRef"]}}
            ]}),
            json!({"type":"batch","items":[
                {"intent":{"type":"updateFamilyType","id":"device","hosting":"inline"}},
                {"intent":{"type":"updateFamilyInstance","id":"valve","placement":{"mode":"inline","segmentId":"run","paramT":0.5}}}
            ]}),
        ] {
            let result = attempt(invalid);
            assert!(
                matches!(result, Err(IntentError::InvalidInput { .. })),
                "{result:?}"
            );
        }
        for (invalid, expected) in [
            (
                json!({"type":"updateMepNode","id":"start","position":[7,23,5]}),
                ValidationErrorCode::DegenerateSegment,
            ),
            (
                json!({"type":"updateMepSystem","id":"system","domain":"hotWater"}),
                ValidationErrorCode::MepDomainMismatch,
            ),
        ] {
            assert!(
                matches!(attempt(invalid),Err(IntentError::ValidationFailed(errors)) if errors.iter().any(|e| e.code == expected))
            );
        }
    }

    #[test]
    fn connect_equipment_reuses_only_coincident_unambiguous_ports_in_one_system() {
        use bimbo_schema::ModelIndex;
        use serde_json::json;

        let mut gen = SequentialIdGenerator::new();
        let base = seed_full_model();
        let place = |id: &str, x: f64| {
            json!({
                "type":"placeFamilyInstance","storeyId":"storey:1","typeId":"device","id":id,"name":id,
                "placement":{"mode":"free","placement":{"position":[x,2,1],"rotation":[0,0,0,1]}}
            })
        };
        let connect = |system: &str, from: &str, to: &str| {
            json!({
                "type":"connectEquipment","systemId":system,"kind":"wire","typeId":"wire",
                "from":{"instanceId":from,"connectorId":"supply"},
                "to":{"instanceId":to,"connectorId":"supply"}
            })
        };
        let setup: Intent = serde_json::from_value(json!({"type":"batch","items":[
            {"intent":{"type":"createProfileType","id":"wire","name":"Wire","usage":"other",
                       "materialId":"mat:1","profile":{"kind":"circle","radius":0.005}}},
            {"intent":{"type":"createFamilyType","id":"device","name":"Device","category":"sensor",
                       "hosting":"free","shape":{"kind":"primitives","items":[{"kind":"box","min":[0,0,0],"max":[0.1,0.1,0.1]}]},
                       "connectors":[{"id":"supply","position":[0,0,0],"direction":[1,0,0],"domain":"power",
                        "profile":{"kind":"circle","radius":0.005},"ratedSpecs":{"kind":"electrical",
                         "voltageV":230,"phases":1,"poles":1,"powerFactor":1,"loadVa":100}}]}},
            {"as":"$first","intent":place("A",2.0)},{"intent":place("B",3.0)},{"intent":place("C",1.0)},
            {"intent":{"type":"createMepSystem","id":"main","name":"Main","domain":"power","color":"#FFFF00",
                       "specs":{"kind":"electrical","voltageV":230,"phases":1,"breakerAmps":1.5}}},
            {"intent":{"type":"createMepSystem","id":"backup","name":"Backup","domain":"power","color":"#FF8800"}},
            {"intent":connect("main","$first","B")},
            {"intent":connect("main","C","A")},
            {"intent":connect("backup","A","B")}
        ]})).unwrap();
        let compiled = compile_intent(&base, &setup, "connect", &mut gen).unwrap();
        let model = apply_compiled(&base, &compiled);
        assert!(!compiled.diagnostics.iter().any(|d| matches!(
            d.code.as_str(),
            "MEP_DUPLICATE_PORT_BINDING" | "MEP_DISCONNECTED_SUBGRAPH" | "CIRCUIT_BREAKER_OVERLOAD"
        )));
        let index = ModelIndex::build(&model);
        assert_eq!(index.nodes_of_system("main").len(), 3);
        assert_eq!(index.nodes_of_system("backup").len(), 2);
        let a = index
            .nodes_connected_to_instance("A")
            .iter()
            .find(|e| e.parent() == Some("main"))
            .unwrap()
            .id();
        assert_eq!(index.incident_segments(a).len(), 2);

        // A parallel run reuses both ports without replacing their entities.
        let mut path = connect("main", "A", "B");
        path["waypoints"] = json!([[2.5, 2, 2]]);
        let route: Intent = serde_json::from_value(path).unwrap();
        let repeat = compile_intent(&model, &route, "parallel", &mut gen).unwrap();
        assert_eq!(repeat.created_ids.len(), 3);
        assert!(repeat.updated_ids.is_empty());
        let repeated = apply_compiled(&model, &repeat);
        assert_eq!(ModelIndex::build(&repeated).incident_segments(a).len(), 3);

        // A legacy duplicate is advisory and cannot inflate a 300 VA circuit to 400 VA.
        let duplicate: Intent = serde_json::from_value(json!({
            "type":"createMepNode","id":"duplicate","systemId":"main","name":"Extra binding",
            "kind":"port","position":[2,2,1],"portRef":{"instanceId":"A","connectorId":"supply"}
        }))
        .unwrap();
        let binding = compile_intent(&model, &duplicate, "duplicate", &mut gen).unwrap();
        let ambiguous = apply_compiled(&model, &binding);
        let warning = binding
            .diagnostics
            .iter()
            .find(|d| d.code == "MEP_DUPLICATE_PORT_BINDING")
            .unwrap();
        assert_eq!(warning.severity, DiagnosticSeverity::Warning);
        assert!(warning.entity_ids.iter().any(|id| id == a));
        assert!(warning.entity_ids.iter().any(|id| id == "duplicate"));
        assert!(!binding
            .diagnostics
            .iter()
            .any(|d| d.code == "CIRCUIT_BREAKER_OVERLOAD"));
        assert!(
            matches!(compile_intent(&ambiguous, &route, "ambiguous", &mut gen),
            Err(IntentError::InvalidInput{ message }) if message.contains("ambiguous"))
        );

        // Existing topology is never moved to an equipment connector by this operation.
        let shift: Intent = serde_json::from_value(json!({
            "type":"updateMepNode","id":a,"position":[2.02,2,1]
        }))
        .unwrap();
        let move_port = compile_intent(&model, &shift, "move", &mut gen).unwrap();
        let drifted = apply_compiled(&model, &move_port);
        assert!(move_port
            .diagnostics
            .iter()
            .any(|d| d.code == "PORT_POSITION_MISMATCH"));
        assert!(
            matches!(compile_intent(&drifted, &route, "drift", &mut gen),
            Err(IntentError::InvalidInput{ message }) if message.contains(a))
        );
    }

    #[test]
    fn mep_routing_intents_and_diagnostics() {
        use bimbo_schema::{
            ConnectorSpecs, MepDomain, MepNodeKind, MepSegmentKind, MepSystemSpecs, PortRef,
        };

        let mut model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let setup = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$s2".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        section_id: None,
                        building_id: Some("bldg:1".into()),
                        name: "Level 2".into(),
                        elevation: 3.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$p_pipe".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "DN50 Pipe".into(),
                        usage: ProfileUsage::Pipe,
                        profile: Profile2::Circle { radius: 0.05 },
                        material_id: "mat:1".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$p_tray".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "Tray 100x50".into(),
                        usage: ProfileUsage::CableTray,
                        profile: Profile2::Rect {
                            width: 0.1,
                            height: 0.05,
                        },
                        material_id: "mat:1".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$p_cable".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "Big Cable".into(),
                        usage: ProfileUsage::Conduit,
                        profile: Profile2::Circle { radius: 0.03 },
                        material_id: "mat:1".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_valve".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Valve".into(),
                        category: ComponentCategory::Valve,
                        hosting: HostingMode::Inline,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Box {
                                min: [-0.05, -0.05, -0.05],
                                max: [0.05, 0.05, 0.05],
                                material_id: None,
                            }],
                        },
                        connectors: Vec::new(),
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_pump".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Pump".into(),
                        category: ComponentCategory::PlumbingEquipment,
                        hosting: HostingMode::Free,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Box {
                                min: [-0.2, -0.2, 0.0],
                                max: [0.2, 0.2, 0.4],
                                material_id: None,
                            }],
                        },
                        connectors: vec![ConnectorDef {
                            id: "out".into(),
                            position: [0.2, 0.0, 0.2],
                            direction: [1.0, 0.0, 0.0],
                            domain: MepDomain::ColdWater,
                            flow: FlowDirection::Out,
                            profile: Profile2::Circle { radius: 0.05 },
                            rated_specs: None,
                        }],
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_fixture".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Sink".into(),
                        category: ComponentCategory::Sanitary,
                        hosting: HostingMode::Free,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Box {
                                min: [-0.2, -0.2, 0.0],
                                max: [0.2, 0.2, 0.8],
                                material_id: None,
                            }],
                        },
                        connectors: vec![ConnectorDef {
                            id: "cw_in".into(),
                            position: [-0.2, 0.0, 0.5],
                            direction: [-1.0, 0.0, 0.0],
                            domain: MepDomain::ColdWater,
                            flow: FlowDirection::In,
                            profile: Profile2::Circle { radius: 0.05 },
                            rated_specs: None,
                        }],
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_panel".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Panel".into(),
                        category: ComponentCategory::ElectricalPanel,
                        hosting: HostingMode::Free,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Box {
                                min: [-0.2, -0.2, 0.0],
                                max: [0.2, 0.2, 0.6],
                                material_id: None,
                            }],
                        },
                        connectors: vec![ConnectorDef {
                            id: "feed".into(),
                            position: [0.2, 0.0, 0.3],
                            direction: [1.0, 0.0, 0.0],
                            domain: MepDomain::Power,
                            flow: FlowDirection::Out,
                            profile: Profile2::Circle { radius: 0.02 },
                            rated_specs: Some(ConnectorSpecs::Electrical {
                                voltage_v: 230.0,
                                phases: 1,
                                poles: 2,
                                load_va: 0.0,
                                power_factor: 1.0,
                            }),
                        }],
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ft_load".into()),
                    intent: Box::new(Intent::CreateFamilyType {
                        id: None,
                        name: "Oven".into(),
                        category: ComponentCategory::Outlet,
                        hosting: HostingMode::Free,
                        shape: ShapeAsset::Primitives {
                            items: vec![SolidPrim::Box {
                                min: [-0.2, -0.2, 0.0],
                                max: [0.2, 0.2, 0.8],
                                material_id: None,
                            }],
                        },
                        connectors: vec![ConnectorDef {
                            id: "pwr_in".into(),
                            position: [-0.2, 0.0, 0.3],
                            direction: [-1.0, 0.0, 0.0],
                            domain: MepDomain::Power,
                            flow: FlowDirection::In,
                            profile: Profile2::Circle { radius: 0.02 },
                            rated_specs: Some(ConnectorSpecs::Electrical {
                                voltage_v: 230.0,
                                phases: 1,
                                poles: 2,
                                load_va: 5000.0, // > 16A * 230V = 3680 VA
                                power_factor: 1.0,
                            }),
                        }],
                        allow_scale_override: false,
                        ifc_class_hint: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$pump".into()),
                    intent: Box::new(Intent::PlaceFamilyInstance {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_pump".into(),
                        name: "Pump 1".into(),
                        placement: HostPlacement::Free {
                            placement: Placement3 {
                                position: [1.0, 1.0, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                            },
                        },
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$sink".into()),
                    intent: Box::new(Intent::PlaceFamilyInstance {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_fixture".into(),
                        name: "Sink 1".into(),
                        placement: HostPlacement::Free {
                            placement: Placement3 {
                                position: [5.0, 1.0, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                            },
                        },
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$panel".into()),
                    intent: Box::new(Intent::PlaceFamilyInstance {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_panel".into(),
                        name: "Main Panel".into(),
                        placement: HostPlacement::Free {
                            placement: Placement3 {
                                position: [1.0, 3.0, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                            },
                        },
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$oven".into()),
                    intent: Box::new(Intent::PlaceFamilyInstance {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$ft_load".into(),
                        name: "Oven 1".into(),
                        placement: HostPlacement::Free {
                            placement: Placement3 {
                                position: [4.0, 3.0, 0.0],
                                rotation: [0.0, 0.0, 0.0, 1.0],
                            },
                        },
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
            ],
        };
        let c_setup = compile_intent(&model, &setup, "mep-setup", &mut gen).unwrap();
        model = apply_compiled(&model, &c_setup);
        let s2_id = c_setup.ref_map["$s2"].clone();
        let p_pipe = c_setup.ref_map["$p_pipe"].clone();
        let p_tray = c_setup.ref_map["$p_tray"].clone();
        let p_cable = c_setup.ref_map["$p_cable"].clone();
        let ft_valve = c_setup.ref_map["$ft_valve"].clone();
        let pump_id = c_setup.ref_map["$pump"].clone();
        let sink_id = c_setup.ref_map["$sink"].clone();
        let panel_id = c_setup.ref_map["$panel"].clone();
        let oven_id = c_setup.ref_map["$oven"].clone();

        // 1. Cold water system: routeMepPolyline + placeInlineOnSegment + branchFromSegment + createRiserAcrossStoreys
        let cw_batch = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$sys_cw".into()),
                    intent: Box::new(Intent::CreateMepSystem {
                        id: None,
                        parent_id: Some("bldg:1".into()),
                        name: "Cold Water".into(),
                        domain: MepDomain::ColdWater,
                        color: "#1E88E5".into(),
                        source_instance_id: Some(pump_id.clone()),
                        specs: Some(MepSystemSpecs::Fluid {
                            medium: "water".into(),
                            design_temp_c: Some(15.0),
                            design_pressure_pa: None,
                            min_slope: None,
                        }),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$cw_main".into()),
                    intent: Box::new(Intent::RouteMepPolyline {
                        system_id: "$sys_cw".into(),
                        kind: MepSegmentKind::Pipe,
                        type_id: p_pipe.clone(),
                        points: vec![[1.2, 1.0, 0.2], [4.8, 1.0, 0.2]],
                        start_node_id: None,
                        end_node_id: None,
                        storey_id: Some("storey:1".into()),
                        insulation_thickness: Some(0.02),
                        roll_rad: 0.0,
                        hosted_in_carrier_id: None,
                        name: Some("CW Main".into()),
                    }),
                },
                BatchItem {
                    as_ref: Some("$valve".into()),
                    intent: Box::new(Intent::PlaceInlineOnSegment {
                        id: None,
                        storey_id: None,
                        segment_id: "$cw_main".into(),
                        param_t: 0.75,
                        type_id: ft_valve,
                        name: Some("Isolation Valve".into()),
                        roll_rad: 0.0,
                        mirrored: false,
                        material_override_id: None,
                        scale: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$tee".into()),
                    intent: Box::new(Intent::BranchFromSegment {
                        segment_id: "$cw_main".into(),
                        split_at_t: Some(0.5),
                        split_point: None,
                        new_node_kind: Some(MepNodeKind::Tee),
                        branch_kind: None,
                        branch_type_id: p_pipe.clone(),
                        branch_points: vec![[3.0, 2.0, 0.2]],
                        end_node_id: None,
                        insulation_thickness: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$riser".into()),
                    intent: Box::new(Intent::CreateRiserAcrossStoreys {
                        system_id: "$sys_cw".into(),
                        xy: [3.0, 2.0],
                        from_storey_id: "storey:1".into(),
                        to_storey_id: s2_id,
                        kind: MepSegmentKind::Pipe,
                        type_id: p_pipe.clone(),
                        tap_offset_z: Some(0.5),
                        insulation_thickness: None,
                    }),
                },
            ],
        };
        let c_cw = compile_intent(&model, &cw_batch, "cw-batch", &mut gen).unwrap();
        model = apply_compiled(&model, &c_cw);

        // Valve was at param_t = 0.75, split at t = 0.5 -> moved to second half at param_t = 0.5!
        let valve_id = &c_cw.ref_map["$valve"];
        let Entity::FamilyInstance(valve) = model.entities[valve_id].as_ref() else {
            panic!("expected FamilyInstance");
        };
        match &valve.placement {
            HostPlacement::Inline {
                segment_id,
                param_t,
                ..
            } => {
                assert_ne!(segment_id, &c_cw.ref_map["$cw_main"]);
                assert!((*param_t - 0.5).abs() < 1e-6);
            }
            other => panic!("expected Inline placement, got {other:?}"),
        }

        // CW diagnostics should include MEP_DISCONNECTED_SUBGRAPH (riser disconnected from main) and MEP_OPEN_FREE_END
        assert!(c_cw
            .diagnostics
            .iter()
            .any(|d| d.code == "MEP_DISCONNECTED_SUBGRAPH"));
        assert!(c_cw
            .diagnostics
            .iter()
            .any(|d| d.code == "MEP_OPEN_FREE_END"));

        // ConnectEquipment connects Pump -> Sink cleanly
        let conn_eq = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$sys_cw2".into()),
                    intent: Box::new(Intent::CreateMepSystem {
                        id: None,
                        parent_id: None,
                        name: "CW Direct".into(),
                        domain: MepDomain::ColdWater,
                        color: "#0099FF".into(),
                        source_instance_id: Some(pump_id.clone()),
                        specs: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$conn_pipe".into()),
                    intent: Box::new(Intent::ConnectEquipment {
                        system_id: "$sys_cw2".into(),
                        from: PortRef {
                            instance_id: pump_id.clone(),
                            connector_id: "out".into(),
                        },
                        to: PortRef {
                            instance_id: sink_id.clone(),
                            connector_id: "cw_in".into(),
                        },
                        waypoints: vec![[3.0, 1.0, 0.2]],
                        kind: MepSegmentKind::Pipe,
                        type_id: p_pipe.clone(),
                        insulation_thickness: None,
                        roll_rad: 0.0,
                    }),
                },
            ],
        };
        let c_eq = compile_intent(&model, &conn_eq, "conn-eq", &mut gen).unwrap();
        model = apply_compiled(&model, &c_eq);

        // Deleting pump_id must fail with EntityInUse (referenced by Port node & source_instance_id)
        assert!(matches!(
            compile_intent(
                &model,
                &Intent::DeleteEntity {
                    id: pump_id,
                    cascade: true,
                },
                "del-pump",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));

        // 2. Remaining diagnostics: MEP_INSUFFICIENT_SLOPE, PORT_POSITION_MISMATCH, CIRCUIT_BREAKER_OVERLOAD, CARRIER_OVERFILLED
        let diag_batch = Intent::Batch {
            items: vec![
                // Flat sewage segment -> MEP_INSUFFICIENT_SLOPE
                BatchItem {
                    as_ref: Some("$sys_sew".into()),
                    intent: Box::new(Intent::CreateMepSystem {
                        id: None,
                        parent_id: None,
                        name: "Sewage".into(),
                        domain: MepDomain::Sewage,
                        color: "#795548".into(),
                        source_instance_id: None,
                        specs: Some(MepSystemSpecs::Fluid {
                            medium: "wastewater".into(),
                            design_temp_c: None,
                            design_pressure_pa: None,
                            min_slope: Some(0.02),
                        }),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::RouteMepPolyline {
                        system_id: "$sys_sew".into(),
                        kind: MepSegmentKind::Pipe,
                        type_id: p_pipe,
                        points: vec![[0.0, 4.0, 0.2], [5.0, 4.0, 0.2]],
                        start_node_id: None,
                        end_node_id: None,
                        storey_id: None,
                        insulation_thickness: None,
                        roll_rad: 0.0,
                        hosted_in_carrier_id: None,
                        name: Some("Flat Drain".into()),
                    }),
                },
                // Electrical system with 16A breaker and 5000 VA load + carrier tray overfilled + mismatched port pos
                BatchItem {
                    as_ref: Some("$sys_pwr".into()),
                    intent: Box::new(Intent::CreateMepSystem {
                        id: None,
                        parent_id: None,
                        name: "Power 16A".into(),
                        domain: MepDomain::Power,
                        color: "#E53935".into(),
                        source_instance_id: Some(panel_id.clone()),
                        specs: Some(MepSystemSpecs::Electrical {
                            voltage_v: 230.0,
                            phases: 1,
                            breaker_amps: Some(16.0),
                            poles: Some(2),
                            circuit_code: Some("C1".into()),
                        }),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$n_panel".into()),
                    intent: Box::new(Intent::CreateMepNode {
                        id: None,
                        system_id: "$sys_pwr".into(),
                        name: "Panel Feed".into(),
                        position: [1.5, 3.0, 0.3], // intentionally 0.3m away from [1.2, 3.0, 0.3] -> PORT_POSITION_MISMATCH
                        kind: MepNodeKind::Port,
                        storey_id: None,
                        port_ref: Some(PortRef {
                            instance_id: panel_id,
                            connector_id: "feed".into(),
                        }),
                        fitting_instance_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$n_oven".into()),
                    intent: Box::new(Intent::CreateMepNode {
                        id: None,
                        system_id: "$sys_pwr".into(),
                        name: "Oven In".into(),
                        position: [3.8, 3.0, 0.3],
                        kind: MepNodeKind::Port,
                        storey_id: None,
                        port_ref: Some(PortRef {
                            instance_id: oven_id,
                            connector_id: "pwr_in".into(),
                        }),
                        fitting_instance_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$tray".into()),
                    intent: Box::new(Intent::CreateMepSegment {
                        id: None,
                        system_id: "$sys_pwr".into(),
                        name: Some("Cable Tray".into()),
                        kind: MepSegmentKind::CableTray,
                        type_id: p_tray,
                        start_node_id: "$n_panel".into(),
                        end_node_id: "$n_oven".into(),
                        mid_point: None,
                        roll_rad: 0.0,
                        insulation_thickness: None,
                        hosted_in_carrier_id: None,
                        meta: None,
                    }),
                },
                // Cable radius 0.03 -> area 0.002827 / tray area 0.005 = 56.5% > 40% -> CARRIER_OVERFILLED
                BatchItem {
                    as_ref: Some("$cable".into()),
                    intent: Box::new(Intent::CreateMepSegment {
                        id: None,
                        system_id: "$sys_pwr".into(),
                        name: Some("Feeder Cable".into()),
                        kind: MepSegmentKind::Cable,
                        type_id: p_cable,
                        start_node_id: "$n_panel".into(),
                        end_node_id: "$n_oven".into(),
                        mid_point: None,
                        roll_rad: 0.0,
                        insulation_thickness: None,
                        hosted_in_carrier_id: Some("$tray".into()),
                        meta: None,
                    }),
                },
            ],
        };
        let c_diag = compile_intent(&model, &diag_batch, "mep-diags", &mut gen).unwrap();
        let codes: Vec<&str> = c_diag.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(
            codes.contains(&"MEP_INSUFFICIENT_SLOPE"),
            "codes: {codes:?}"
        );
        assert!(
            codes.contains(&"PORT_POSITION_MISMATCH"),
            "codes: {codes:?}"
        );
        assert!(
            codes.contains(&"CIRCUIT_BREAKER_OVERLOAD"),
            "codes: {codes:?}"
        );
        assert!(codes.contains(&"CARRIER_OVERFILLED"), "codes: {codes:?}");
    }

    #[test]
    fn t4_all_8_entities_sync_group_terrain_and_diagnostics() {
        use bimbo_schema::{
            CoveringKind, CoveringSurface, Discipline, GroupKind, HeightField, LinearArray,
            MassForm, MassOperation, MassUsage, PhaseKind, PhaseSpan, RebarSpec, SiteElementKind,
            SiteGeometry,
        };

        let mut model = seed_full_model();
        let mut gen = SequentialIdGenerator::new();

        let batch = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$ph1".into()),
                    intent: Box::new(Intent::CreatePhase {
                        id: None,
                        parent_id: None,
                        name: "Phase 1".into(),
                        order: 1,
                        kind: PhaseKind::Existing,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$ph2".into()),
                    intent: Box::new(Intent::CreatePhase {
                        id: None,
                        parent_id: None,
                        name: "Phase 2".into(),
                        order: 2,
                        kind: PhaseKind::NewConstruction,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$asm_cov".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Facade Finish".into(),
                        usage: AssemblyUsage::Covering,
                        layers: vec![MaterialLayer {
                            material_id: "mat:1".into(),
                            thickness: 0.03,
                            role: LayerRole::Finish,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$terr".into()),
                    intent: Box::new(Intent::CreateTerrain {
                        id: None,
                        parent_id: None,
                        name: "Main Site Terrain".into(),
                        type_id: None,
                        surface: HeightField {
                            boundary: rect_region(-10.0, -10.0, 30.0, 30.0),
                            points: vec![[0.0, 0.0, 0.0], [20.0, 20.0, 1.5]],
                            breaklines: Vec::new(),
                        },
                        base_thickness: 2.0,
                        excavations: Vec::new(),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::AddTerrainPoints {
                        terrain_id: "$terr".into(),
                        points: vec![[10.0, 10.0, 0.8]],
                        breaklines: Vec::new(),
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::ExcavateTerrain {
                        terrain_id: "$terr".into(),
                        geometry: rect_region(1.0, 1.0, 9.0, 9.0),
                        bottom_elevation: -2.0,
                    }),
                },
                BatchItem {
                    as_ref: Some("$road".into()),
                    intent: Box::new(Intent::CreateSiteElement {
                        id: None,
                        parent_id: None,
                        name: "Access Road".into(),
                        kind: SiteElementKind::Road,
                        type_id: None,
                        geometry: SiteGeometry::Corridor {
                            path: vec![Curve2::line([-8.0, -5.0], [20.0, -5.0])],
                            width: 4.0,
                        },
                        elevation_offset: 0.1,
                        drape_on_terrain: true,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$cov".into()),
                    intent: Box::new(Intent::CreateCovering {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "$asm_cov".into(),
                        name: "South Plaster".into(),
                        kind: CoveringKind::Plaster,
                        host_id: Some("wall:1".into()),
                        surface: CoveringSurface::WallFace {
                            wall_id: "wall:1".into(),
                            side: WallSide::Left,
                            u_start: 0.0,
                            u_end: 5.0,
                            z_start: 0.0,
                            z_end: 2.8,
                        },
                        meta: Some(EntityMeta {
                            phase: Some(PhaseSpan {
                                created_phase_id: "$ph1".into(),
                                demolished_phase_id: Some("$ph2".into()),
                            }),
                            ..EntityMeta::default()
                        }),
                    }),
                },
                BatchItem {
                    as_ref: Some("$rebar".into()),
                    intent: Box::new(Intent::CreateReinforcement {
                        id: None,
                        host_id: "slab:1".into(),
                        name: Some("Slab Mesh".into()),
                        material_id: "mat:1".into(),
                        diameter: 0.012,
                        grade: "B500B".into(),
                        spec: RebarSpec::BarSet {
                            path: vec![Curve3::Line {
                                start: [0.5, 0.5, -0.1],
                                end: [4.5, 0.5, -0.1],
                            }],
                            bend_radius: 0.03,
                            distribution: Some(LinearArray {
                                direction: [0.0, 1.0, 0.0],
                                spacing: 0.2,
                                count: 5,
                            }),
                        },
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$mass1".into()),
                    intent: Box::new(Intent::CreateMass {
                        id: None,
                        parent_id: Some("bldg:1".into()),
                        name: "Podium".into(),
                        operation: MassOperation::Solid,
                        usage: MassUsage::Commercial,
                        form: MassForm::Lofted {
                            base: Polygon2 {
                                outer: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
                                holes: Vec::new(),
                            },
                            top: Polygon2 {
                                outer: vec![[0.5, 0.5], [3.5, 0.5], [3.5, 3.5], [0.5, 3.5]],
                                holes: Vec::new(),
                            },
                            base_offset: 0.0,
                            height: 4.0,
                        },
                        nominal_depth: Some(18.0),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$link".into()),
                    intent: Box::new(Intent::CreateModelLink {
                        id: None,
                        parent_id: Some("bldg:1".into()),
                        name: "MEP Link".into(),
                        uri: "file:///models/mep.bimbo.json".into(),
                        discipline: Discipline::Mep,
                        placement: Placement3 {
                            position: [0.0, 0.0, 0.0],
                            rotation: [0.0, 0.0, 0.0, 1.0],
                        },
                        read_only: true,
                        pinned_revision: Some(2),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$unit_wall".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "storey:1".into(),
                        type_id: "asm:1".into(),
                        name: "Unit Wall".into(),
                        curve: Some(Curve2::line([12.0, 0.0], [16.0, 0.0])),
                        start: None,
                        end: None,
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$unit_open".into()),
                    intent: Box::new(Intent::CreateOpening {
                        id: None,
                        host_id: None,
                        wall_id: Some("$unit_wall".into()),
                        name: "Unit Door".into(),
                        kind: OpeningKind::Door,
                        type_id: None,
                        placement: Some(OpeningPlacement::Wall {
                            offset_along_axis: 1.0,
                            sill_height: 0.0,
                            width: 0.9,
                            height: 2.1,
                        }),
                        offset_along_axis: None,
                        sill_height: None,
                        width: None,
                        height: None,
                        flip_facing: false,
                        flip_hand: false,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$grp_unit".into()),
                    intent: Box::new(Intent::CreateGroup {
                        id: None,
                        parent_id: Some("storey:1".into()),
                        name: "Unit A".into(),
                        kind: GroupKind::TypicalApartment,
                        member_ids: vec!["$unit_wall".into()],
                        template_key: Some("apt-1".into()),
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$s2".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        section_id: None,
                        building_id: Some("bldg:1".into()),
                        name: "Upper".into(),
                        elevation: 3.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$grp_copy".into()),
                    intent: Box::new(Intent::SyncGroupFromTemplate {
                        source_group_id: "$grp_unit".into(),
                        target_parent_id: "$s2".into(),
                        offset: [0.0, 5.0, 0.0],
                        rotation_z: 0.0,
                        target_name: Some("Unit A Upper".into()),
                        template_key: None,
                    }),
                },
            ],
        };

        let compiled = compile_intent(&model, &batch, "t4-all", &mut gen).unwrap();
        model = apply_compiled(&model, &compiled);

        // Verify $cov resolved PhaseSpan $refs
        let Entity::Covering(cov) = model.entities[&compiled.ref_map["$cov"]].as_ref() else {
            panic!("expected Covering");
        };
        assert_eq!(
            cov.meta.phase.as_ref().unwrap().created_phase_id,
            compiled.ref_map["$ph1"]
        );

        // Verify SyncGroupFromTemplate cloned unit wall + child opening into $s2 shifted by y=+5
        let Entity::Group(grp2) = model.entities[&compiled.ref_map["$grp_copy"]].as_ref() else {
            panic!("expected Group");
        };
        assert_eq!(grp2.member_ids.len(), 1);
        let cloned_wall_id = &grp2.member_ids[0];
        let Entity::Wall(cw) = model.entities[cloned_wall_id].as_ref() else {
            panic!("expected cloned Wall");
        };
        assert_eq!(cw.parent.as_deref(), Some(compiled.ref_map["$s2"].as_str()));
        assert!((cw.curve.start()[1] - 5.0).abs() < 1e-6);
        let cloned_index = bimbo_schema::ModelIndex::build(&model);
        assert_eq!(cloned_index.openings_of(cloned_wall_id).len(), 1);

        // Deleting Phase $ph1 blocked while $cov uses it
        assert!(matches!(
            compile_intent(
                &model,
                &Intent::DeleteEntity {
                    id: compiled.ref_map["$ph1"].clone(),
                    cascade: true,
                },
                "del-ph1",
                &mut gen,
            ),
            Err(IntentError::EntityInUse { .. })
        ));

        // Cascade deleting slab:1 also deletes child Reinforcement $rebar!
        let del_slab = compile_intent(
            &model,
            &Intent::DeleteEntity {
                id: "slab:1".into(),
                cascade: true,
            },
            "del-slab",
            &mut gen,
        )
        .unwrap();
        assert!(del_slab.deleted_ids.contains(&compiled.ref_map["$rebar"]));

        // Trigger all 3 T4 diagnostics: MASS_OVERLAP, REBAR_OUTSIDE_HOST_BBOX, EXCAVATION_OUTSIDE_TERRAIN
        let diag_batch = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMass {
                        id: None,
                        parent_id: Some("bldg:1".into()),
                        name: "Overlapping Solid Mass".into(),
                        operation: bimbo_schema::MassOperation::Solid,
                        usage: bimbo_schema::MassUsage::Other,
                        form: bimbo_schema::MassForm::Extruded {
                            base: rect_region(1.0, 1.0, 3.0, 3.0),
                            base_offset: 0.0,
                            height: 2.0,
                        },
                        nominal_depth: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateReinforcement {
                        id: None,
                        host_id: "slab:1".into(),
                        name: Some("Too Long Rebar".into()),
                        material_id: "mat:1".into(),
                        diameter: 0.012,
                        grade: "B500B".into(),
                        spec: RebarSpec::BarSet {
                            path: vec![Curve3::Line {
                                start: [-5.0, 0.5, -0.1],
                                end: [15.0, 0.5, -0.1],
                            }],
                            bend_radius: 0.03,
                            distribution: None,
                        },
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::ExcavateTerrain {
                        terrain_id: compiled.ref_map["$terr"].clone(),
                        geometry: rect_region(25.0, 25.0, 35.0, 35.0),
                        bottom_elevation: -1.0,
                    }),
                },
            ],
        };
        let c_diag = compile_intent(&model, &diag_batch, "t4-diags", &mut gen).unwrap();
        let codes: Vec<&str> = c_diag.diagnostics.iter().map(|d| d.code.as_str()).collect();
        assert!(codes.contains(&"MASS_OVERLAP"), "codes: {codes:?}");
        assert!(
            codes.contains(&"REBAR_OUTSIDE_HOST_BBOX"),
            "codes: {codes:?}"
        );
        assert!(
            codes.contains(&"EXCAVATION_OUTSIDE_TERRAIN"),
            "codes: {codes:?}"
        );
    }

    #[test]
    fn move_entity_stretches_connected_room_walls_atomically() {
        let mut model = empty_model();
        let mut gen = SequentialIdGenerator::new();
        let setup = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$mat".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "Concrete".into(),
                        category: MaterialCategory::Concrete,
                        color: "#bfbfbf".into(),
                        opacity: 1.0,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$wt".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Wall 200".into(),
                        usage: AssemblyUsage::Wall,
                        layers: vec![MaterialLayer {
                            material_id: "$mat".into(),
                            thickness: 0.2,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$bldg".into()),
                    intent: Box::new(Intent::CreateBuilding {
                        id: None,
                        name: "B1".into(),
                        placement: Placement2::default(),
                        kind: BuildingKind::Residential,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$st".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        building_id: Some("$bldg".into()),
                        section_id: None,
                        name: "L1".into(),
                        elevation: 0.0,
                        height: 3.0,
                        kind: StoreyKind::Ground,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$w_south".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$st".into(),
                        type_id: "$wt".into(),
                        name: "South".into(),
                        curve: None,
                        start: Some([0.0, 0.0]),
                        end: Some([4.0, 0.0]),
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$w_east".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$st".into(),
                        type_id: "$wt".into(),
                        name: "East".into(),
                        curve: None,
                        start: Some([4.0, 0.0]),
                        end: Some([4.0, 3.0]),
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$w_north".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$st".into(),
                        type_id: "$wt".into(),
                        name: "North".into(),
                        curve: None,
                        start: Some([4.0, 3.0]),
                        end: Some([0.0, 3.0]),
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$w_west".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$st".into(),
                        type_id: "$wt".into(),
                        name: "West".into(),
                        curve: None,
                        start: Some([0.0, 3.0]),
                        end: Some([0.0, 0.0]),
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
            ],
        };

        let c_setup = compile_intent(&model, &setup, "setup", &mut gen).unwrap();
        model = apply_compiled(&model, &c_setup);
        let north_id = c_setup.ref_map["$w_north"].clone();
        let east_id = c_setup.ref_map["$w_east"].clone();
        let west_id = c_setup.ref_map["$w_west"].clone();
        let south_id = c_setup.ref_map["$w_south"].clone();

        // Move North wall +2.0m in +Y with stretch_connected: true
        let move_north = compile_intent(
            &model,
            &Intent::MoveEntity {
                entity_id: north_id.clone(),
                delta: [0.0, 2.0, 0.0],
                stretch_connected: true,
            },
            "move-north",
            &mut gen,
        )
        .unwrap();
        assert_eq!(move_north.updated_ids.len(), 3);
        assert!(move_north.updated_ids.contains(&north_id));
        assert!(move_north.updated_ids.contains(&east_id));
        assert!(move_north.updated_ids.contains(&west_id));
        assert!(!move_north.updated_ids.contains(&south_id));

        model = apply_compiled(&model, &move_north);
        let Entity::Wall(wn) = model.entities[&north_id].as_ref() else {
            panic!("expected Wall");
        };
        assert_eq!(wn.curve.start(), [4.0, 5.0]);
        assert_eq!(wn.curve.end(), [0.0, 5.0]);

        let Entity::Wall(we) = model.entities[&east_id].as_ref() else {
            panic!("expected Wall");
        };
        assert_eq!(we.curve.start(), [4.0, 0.0]);
        assert_eq!(we.curve.end(), [4.0, 5.0]);

        let Entity::Wall(ww) = model.entities[&west_id].as_ref() else {
            panic!("expected Wall");
        };
        assert_eq!(ww.curve.start(), [0.0, 5.0]);
        assert_eq!(ww.curve.end(), [0.0, 0.0]);
    }

    #[test]
    fn push_pull_entity_updates_heights_and_resolves_refs() {
        let mut model = empty_model();
        let mut gen = SequentialIdGenerator::new();
        let setup = Intent::Batch {
            items: vec![
                BatchItem {
                    as_ref: Some("$mat".into()),
                    intent: Box::new(Intent::CreateMaterial {
                        id: None,
                        name: "Concrete".into(),
                        category: MaterialCategory::Concrete,
                        color: "#bfbfbf".into(),
                        opacity: 1.0,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$wt".into()),
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: None,
                        name: "Wall 200".into(),
                        usage: AssemblyUsage::Wall,
                        layers: vec![MaterialLayer {
                            material_id: "$mat".into(),
                            thickness: 0.2,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$pt".into()),
                    intent: Box::new(Intent::CreateProfileType {
                        id: None,
                        name: "Col 300".into(),
                        usage: ProfileUsage::Structural,
                        profile: Profile2::Rect {
                            width: 0.3,
                            height: 0.3,
                        },
                        material_id: "$mat".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$bldg".into()),
                    intent: Box::new(Intent::CreateBuilding {
                        id: None,
                        name: "B1".into(),
                        placement: Placement2::default(),
                        kind: BuildingKind::Residential,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$s1".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        building_id: Some("$bldg".into()),
                        section_id: None,
                        name: "L1".into(),
                        elevation: 0.0,
                        height: 3.0,
                        kind: StoreyKind::Ground,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$s2".into()),
                    intent: Box::new(Intent::CreateStorey {
                        id: None,
                        parent_id: None,
                        building_id: Some("$bldg".into()),
                        section_id: None,
                        name: "L2".into(),
                        elevation: 3.0,
                        height: 3.0,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$w_fixed".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$s1".into(),
                        type_id: "$wt".into(),
                        name: "Fixed Wall".into(),
                        curve: None,
                        start: Some([0.0, 0.0]),
                        end: Some([4.0, 0.0]),
                        base_offset: 0.0,
                        span: None,
                        height: Some(2.5),
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$w_tostorey".into()),
                    intent: Box::new(Intent::CreateWall {
                        id: None,
                        storey_id: "$s1".into(),
                        type_id: "$wt".into(),
                        name: "ToStorey Wall".into(),
                        curve: None,
                        start: Some([0.0, 2.0]),
                        end: Some([4.0, 2.0]),
                        base_offset: 0.0,
                        span: Some(VerticalSpan::ToStorey {
                            top_storey_id: "$s2".into(),
                            top_offset: 0.0,
                        }),
                        height: None,
                        alignment: WallAlignment::Center,
                        structural: false,
                        room_bounding: true,
                        join_policy: JoinPolicy::Auto,
                        slant_rad: 0.0,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$col".into()),
                    intent: Box::new(Intent::CreateColumn {
                        id: None,
                        storey_id: "$s1".into(),
                        type_id: "$pt".into(),
                        name: "Col 1".into(),
                        base: [2.0, 1.0],
                        top_delta: None,
                        rotation_z: 0.0,
                        base_offset: 0.0,
                        span: None,
                        height: Some(3.0),
                        structural: true,
                        room_bounding: true,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$space".into()),
                    intent: Box::new(Intent::CreateSpace {
                        id: None,
                        storey_id: "$s1".into(),
                        name: "Room".into(),
                        function: SpaceFunction::Living,
                        number: None,
                        geometry: rect_region(0.0, 0.0, 4.0, 2.0),
                        base_offset: 0.0,
                        height: Some(2.8),
                        unheated: false,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: Some("$mass".into()),
                    intent: Box::new(Intent::CreateMass {
                        id: None,
                        parent_id: Some("$bldg".into()),
                        name: "Tower".into(),
                        operation: bimbo_schema::MassOperation::Solid,
                        usage: bimbo_schema::MassUsage::Other,
                        form: bimbo_schema::MassForm::Extruded {
                            base: rect_region(10.0, 0.0, 15.0, 5.0),
                            base_offset: 0.0,
                            height: 12.0,
                        },
                        nominal_depth: None,
                        meta: None,
                    }),
                },
                // Also verify $ref resolution on PushPullEntity & MoveEntity inside a batch
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::PushPullEntity {
                        entity_id: "$w_fixed".into(),
                        delta_height: 0.5,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::PushPullEntity {
                        entity_id: "$w_tostorey".into(),
                        delta_height: 0.25,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::PushPullEntity {
                        entity_id: "$col".into(),
                        delta_height: -0.5,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::PushPullEntity {
                        entity_id: "$space".into(),
                        delta_height: 0.2,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::PushPullEntity {
                        entity_id: "$mass".into(),
                        delta_height: 3.0,
                    }),
                },
            ],
        };

        let compiled = compile_intent(&model, &setup, "pp-all", &mut gen).unwrap();
        model = apply_compiled(&model, &compiled);

        let Entity::Wall(wf) = model.entities[&compiled.ref_map["$w_fixed"]].as_ref() else {
            panic!("expected Wall");
        };
        assert_eq!(wf.span, VerticalSpan::Fixed { height: 3.0 });

        let Entity::Wall(wt) = model.entities[&compiled.ref_map["$w_tostorey"]].as_ref() else {
            panic!("expected Wall");
        };
        assert_eq!(
            wt.span,
            VerticalSpan::ToStorey {
                top_storey_id: compiled.ref_map["$s2"].clone(),
                top_offset: 0.25,
            }
        );

        let Entity::Column(col) = model.entities[&compiled.ref_map["$col"]].as_ref() else {
            panic!("expected Column");
        };
        assert_eq!(col.span, VerticalSpan::Fixed { height: 2.5 });

        let Entity::Space(sp) = model.entities[&compiled.ref_map["$space"]].as_ref() else {
            panic!("expected Space");
        };
        assert!((sp.height - 3.0).abs() < 1e-9);

        let Entity::Mass(ms) = model.entities[&compiled.ref_map["$mass"]].as_ref() else {
            panic!("expected Mass");
        };
        match &ms.form {
            bimbo_schema::MassForm::Extruded { height, .. } => {
                assert!((*height - 15.0).abs() < 1e-9);
            }
            _ => panic!("expected Extruded mass"),
        }
    }
}
