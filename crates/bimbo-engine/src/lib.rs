//! Layer 2: transactional BIM storage engine (Memory & SQLite), CAS, idempotency, auto-undo/redo, and query API.

pub mod canonical;
pub mod clash;
pub mod coordination;
pub mod design;
pub mod engine;
pub mod error;
pub mod norms;
pub mod query;
pub mod sqlite;
pub mod store;
pub mod types;

pub use canonical::{canonical_json_bytes, fingerprint_value, normalize_json, sha256_hex};
pub use clash::{detect_clashes, trace_mep_system, ClashKind, ClashReport, MepSystemTrace};
pub use coordination::{
    coordination_report, CoordinationReport, EquipmentPort, EquipmentRow, RoomScheduleRow,
    RoomZone, SystemRun, SystemScheduleRow,
};
pub use engine::BimEngine;
pub use error::EngineError;
pub use norms::{
    corridor_clear_width_m, evaluate_norms, norms_summary_csv, NormFindingItem, NormStatus,
    NormsConfig, NormsReport,
};
pub use query::{
    build_summary_view, compute_quantities, dependent_entity_ids, list_model_links, run_inspect,
    run_query, BuildingOverview, DocumentSummaryView, EntityQuery, InspectOptions, InspectResult,
    QuantityReport, QueryFilter, QueryResult, SectionOverview, StoreyOverview, DEFAULT_QUERY_LIMIT,
    MAX_QUERY_LIMIT,
};
pub use sqlite::SqliteStore;
pub use store::{
    collect_referenced_asset_sha256s, validate_and_hash_asset, DocumentStore, MemoryStore,
    MAX_ASSET_BYTES,
};
pub use types::{
    AssetBlob, ChangeSet, CommitMetadata, CommitResult, DocumentSummary, RejectCode, RevisionKind,
    RevisionRecord,
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use bimbo_schema::{
        quat_identity, Aabb3, AssemblyTypeEntity, AssemblyUsage, BuildingEntity, BuildingKind,
        ColumnEntity, ComponentCategory, ConnectorDef, CurtainWallEntity, CurtainWallTypeEntity,
        Curve2, Curve3, Entity, EntityMeta, EntityType, FamilyInstanceEntity, FamilyTypeEntity,
        FlowDirection, FootingEntity, FootingGeometry, FootingKind, GridAxisEntity, GridLayoutRule,
        HostPlacement, HostingMode, JoinPolicy, LayerRole, MaterialCategory, MaterialEntity,
        MaterialLayer, MemberEntity, MemberRole, MepDomain, MeshFormat, OpeningEntity, OpeningKind,
        OpeningOperation, OpeningPlacement, OpeningTypeEntity, PatchOp, PatchTransaction,
        Placement2, Placement3, Polygon2, Profile2, ProfileTypeEntity, ProfileUsage, RailingEntity,
        RailingSource, RampEntity, RampPart, Region2, RoofEntity, RoofForm, SectionEntity,
        SectionJustify, ShaftEntity, ShapeAsset, SiteEntity, SlabEntity, SlabKind, SolidPrim,
        SpaceEntity, SpaceFunction, StairConstruction, StairEntity, StairPart, StairTypeEntity,
        StoreyEntity, StoreyKind, VerticalSpan, WallAlignment, WallEntity, WallSide, ZoneEntity,
        ZoneKind,
    };
    use serde_json::json;
    use tempfile::tempdir;

    use super::*;

    fn replace_tx(id: &str, base_revision: u64, entities: Vec<Entity>) -> PatchTransaction {
        let mut map = BTreeMap::new();
        for e in entities {
            map.insert(e.id().to_owned(), Arc::new(e));
        }
        PatchTransaction {
            id: id.to_owned(),
            base_revision,
            ops: vec![PatchOp::ReplaceEntities { entities: map }],
        }
    }

    fn base_building_entities(wall_end_x: f64) -> Vec<Entity> {
        vec![
            Entity::Material(MaterialEntity {
                id: "mat:c".into(),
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
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "wt:1".into(),
                name: "W200".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:c".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
            Entity::Building(BuildingEntity {
                id: "bldg:1".into(),
                name: "House".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "st:1".into(),
                name: "Ground".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "South Wall".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "wt:1".into(),
                curve: Curve2::line([0.0, 0.0], [wall_end_x, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
        ]
    }

    fn run_contract_suite(engine: &BimEngine) {
        // Assert Send + Sync at compile time
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<BimEngine>();

        let doc = engine
            .create_document(Some("house-1".into()), "Test House")
            .unwrap();
        assert_eq!(doc.id, "house-1");
        assert_eq!(doc.revision, 0);
        assert_eq!(doc.entity_count, 1);

        let list = engine.list_documents().unwrap();
        assert_eq!(list.len(), 1);

        // Commit rev 1
        let tx1 = replace_tx("req-1", 0, base_building_entities(6.0));
        let res1 = engine
            .commit_patch(
                "house-1",
                "req-1",
                tx1.clone(),
                CommitMetadata {
                    actor: "agent".into(),
                    intent_json: Some(json!({ "type": "batch" })),
                },
            )
            .unwrap();
        match &res1 {
            CommitResult::Committed {
                change_set,
                can_undo,
                can_redo,
            } => {
                assert_eq!(change_set.revision, 1);
                assert!(*can_undo);
                assert!(!*can_redo);
            }
            other => panic!("expected Committed, got {other:?}"),
        }

        // Idempotent replay with -0.0 normalization returns identical cached Committed
        let mut tx1_neg_zero = replace_tx("req-1", 0, base_building_entities(6.0));
        if let PatchOp::ReplaceEntities { entities } = &mut tx1_neg_zero.ops[0] {
            entities.insert(
                "st:1".into(),
                Arc::new(Entity::Storey(StoreyEntity {
                    id: "st:1".into(),
                    name: "Ground".into(),
                    parent: Some("bldg:1".into()),
                    meta: EntityMeta::default(),
                    elevation: -0.0,
                    height: 3.0,
                    kind: StoreyKind::Ground,
                })),
            );
        }
        let replay = engine
            .commit_patch("house-1", "req-1", tx1_neg_zero, CommitMetadata::default())
            .unwrap();
        assert_eq!(replay, res1);
        assert_eq!(engine.get_snapshot("house-1").unwrap().revision, 1);

        // Same requestId with different payload -> RequestIdConflict
        let tx1_diff = replace_tx("req-1", 0, base_building_entities(8.0));
        let conflict_req = engine
            .commit_patch("house-1", "req-1", tx1_diff, CommitMetadata::default())
            .unwrap();
        assert!(matches!(
            conflict_req,
            CommitResult::Rejected {
                code: RejectCode::RequestIdConflict,
                ..
            }
        ));

        // Stale baseRevision -> Conflict
        let stale_tx = replace_tx("req-stale", 0, base_building_entities(7.0));
        assert_eq!(
            engine
                .commit_patch("house-1", "req-stale", stale_tx, CommitMetadata::default())
                .unwrap(),
            CommitResult::Conflict {
                current_revision: 1
            }
        );

        // Invalid model patch -> Rejected(ValidationFailed), revision unchanged
        let bad_tx = replace_tx(
            "req-bad",
            1,
            vec![Entity::Wall(WallEntity {
                id: "wall:bad".into(),
                name: "Bad".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "wt:missing".into(),
                curve: Curve2::line([0.0, 0.0], [5.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            })],
        );
        assert!(matches!(
            engine
                .commit_patch("house-1", "req-bad", bad_tx, CommitMetadata::default())
                .unwrap(),
            CommitResult::Rejected {
                code: RejectCode::ValidationFailed,
                ..
            }
        ));
        assert_eq!(engine.get_snapshot("house-1").unwrap().revision, 1);

        // Commit rev 2: rename root Site + add wall:2
        let tx2 = replace_tx(
            "req-2",
            1,
            vec![
                Entity::Site(SiteEntity {
                    id: "site:main".into(),
                    name: "Renamed House".into(),
                    parent: None,
                    meta: EntityMeta::default(),
                    world: None,
                    boundary: None,
                }),
                Entity::Wall(WallEntity {
                    id: "wall:2".into(),
                    name: "North Wall".into(),
                    parent: Some("st:1".into()),
                    meta: EntityMeta::default(),
                    type_id: "wt:1".into(),
                    curve: Curve2::line([0.0, 4.0], [6.0, 4.0]),
                    base_offset: 0.0,
                    span: VerticalSpan::Fixed { height: 3.0 },
                    alignment: WallAlignment::Center,
                    structural: false,
                    room_bounding: true,
                    join_policy: JoinPolicy::Auto,
                    slant_rad: 0.0,
                }),
            ],
        );
        let res2 = engine
            .commit_patch("house-1", "req-2", tx2, CommitMetadata::default())
            .unwrap();
        assert!(matches!(res2, CommitResult::Committed { .. }));
        assert_eq!(engine.list_documents().unwrap()[0].name, "Renamed House");

        // Query + summary + inspect
        let summary = engine.summary("house-1").unwrap();
        assert_eq!(summary.revision, 2);
        assert_eq!(summary.buildings.len(), 1);
        assert_eq!(
            summary.buildings[0].storeys[0].counts_by_type[&EntityType::Wall],
            2
        );

        let q = engine
            .query(
                "house-1",
                &EntityQuery {
                    types: Some(vec![EntityType::Wall]),
                    storey_id: Some("st:1".into()),
                    bbox: Some(Aabb3 {
                        min: [0.0, 3.5, 0.0],
                        max: [6.0, 4.5, 3.0],
                    }),
                    compact: true,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q.total, 1);
        assert_eq!(q.items[0]["id"], "wall:2");

        let insp = engine
            .inspect(
                "house-1",
                "wt:1",
                &InspectOptions {
                    include_instances: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(insp.instance_ids, vec!["wall:1", "wall:2"]);

        // Undo rev 2 -> rev 3 (restores rev 1 entities & site name)
        let u1 = engine.undo("house-1", "req-u1", 2, "agent").unwrap();
        assert!(matches!(
            u1,
            CommitResult::Committed {
                change_set: ChangeSet {
                    revision: 3,
                    kind: RevisionKind::Undo,
                    ..
                },
                can_undo: true,
                can_redo: true,
            }
        ));
        assert!(!engine
            .get_snapshot("house-1")
            .unwrap()
            .entities
            .contains_key("wall:2"));
        assert_eq!(engine.list_documents().unwrap()[0].name, "Test House");

        // Undo rev 1 -> rev 4 (back to empty site)
        let u2 = engine.undo("house-1", "req-u2", 3, "agent").unwrap();
        assert!(matches!(
            u2,
            CommitResult::Committed {
                change_set: ChangeSet { revision: 4, .. },
                can_undo: false,
                can_redo: true,
            }
        ));
        assert_eq!(engine.get_snapshot("house-1").unwrap().entities.len(), 1);

        // Undo on empty stack -> NothingToUndo
        assert!(matches!(
            engine.undo("house-1", "req-u3", 4, "agent").unwrap(),
            CommitResult::Rejected {
                code: RejectCode::NothingToUndo,
                ..
            }
        ));

        // Redo rev 1 -> rev 5
        let r1 = engine.redo("house-1", "req-r1", 4, "agent").unwrap();
        assert!(matches!(
            r1,
            CommitResult::Committed {
                change_set: ChangeSet {
                    revision: 5,
                    kind: RevisionKind::Redo,
                    ..
                },
                can_undo: true,
                can_redo: true,
            }
        ));
        assert!(engine
            .get_snapshot("house-1")
            .unwrap()
            .entities
            .contains_key("wall:1"));

        // New commit clears redo stack -> rev 6
        let tx3 = replace_tx(
            "req-3",
            5,
            vec![Entity::Wall(WallEntity {
                id: "wall:3".into(),
                name: "West Wall".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "wt:1".into(),
                curve: Curve2::line([0.0, 0.0], [0.0, 4.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            })],
        );
        let res3 = engine
            .commit_patch("house-1", "req-3", tx3, CommitMetadata::default())
            .unwrap();
        assert!(matches!(
            res3,
            CommitResult::Committed {
                can_undo: true,
                can_redo: false,
                ..
            }
        ));
        assert!(matches!(
            engine.redo("house-1", "req-r2", 6, "agent").unwrap(),
            CommitResult::Rejected {
                code: RejectCode::NothingToRedo,
                ..
            }
        ));

        // Revision log contains all 6 revisions in order
        let log = engine.revision_log("house-1", None, 50).unwrap();
        assert_eq!(log.len(), 6);
        assert_eq!(log[0].revision, 1);
        assert_eq!(log[5].revision, 6);

        // Export -> import round-trip
        let exported = engine.export_json("house-1", true).unwrap();
        let imported = engine
            .import_json(Some("house-copy".into()), &exported)
            .unwrap();
        assert_eq!(imported.id, "house-copy");
        assert_eq!(
            engine.get_snapshot("house-copy").unwrap(),
            engine.get_snapshot("house-1").unwrap()
        );

        let revision = engine.get_snapshot("house-copy").unwrap().revision;
        assert!(!engine
            .delete_document_at_revision("house-copy", revision + 1)
            .unwrap());
        assert!(engine
            .delete_document_at_revision("house-copy", revision)
            .unwrap());
        assert!(matches!(
            engine.get_snapshot("house-copy"),
            Err(EngineError::DocumentNotFound(_))
        ));
    }

    #[test]
    fn memory_store_contract() {
        let engine = BimEngine::in_memory();
        run_contract_suite(&engine);
    }

    #[test]
    fn sqlite_observes_other_writers_and_reused_doc_ids() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("shared.db");
        let studio = BimEngine::open_sqlite(&path).unwrap();
        let mcp = BimEngine::open_sqlite(&path).unwrap();
        studio
            .create_document(Some("shared".into()), "First")
            .unwrap();
        assert_eq!(studio.get_snapshot("shared").unwrap().revision, 0);
        mcp.commit_patch(
            "shared",
            "wall-edit",
            replace_tx("wall-edit", 0, base_building_entities(4.0)),
            CommitMetadata::default(),
        )
        .unwrap();
        assert_eq!(studio.get_snapshot("shared").unwrap().revision, 1);
        assert!(!studio.delete_document_at_revision("shared", 0).unwrap());
        studio.undo("shared", "undo-wall", 1, "architect").unwrap();
        assert_eq!(mcp.get_snapshot("shared").unwrap().revision, 2);
        mcp.delete_document("shared").unwrap();
        assert!(matches!(
            studio.get_snapshot("shared"),
            Err(EngineError::DocumentNotFound(_))
        ));
        mcp.create_document(Some("shared".into()), "Second")
            .unwrap();
        assert_eq!(
            studio.get_snapshot("shared").unwrap().entities["site:main"].name(),
            "Second"
        );
        mcp.delete_document("shared").unwrap();
        mcp.create_document(Some("shared".into()), "Third").unwrap();
        studio
            .commit_patch(
                "shared",
                "replacement",
                replace_tx("replacement", 0, base_building_entities(5.0)),
                CommitMetadata::default(),
            )
            .unwrap();
        let snapshot = studio.get_snapshot("shared").unwrap();
        assert_eq!(snapshot.revision, 1);
        assert_eq!(snapshot.entities["site:main"].name(), "Third");
    }

    #[test]
    fn sqlite_store_contract_and_disk_persistence() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("nested").join("bimbo.db");

        {
            let engine = BimEngine::open_sqlite(&db_path).unwrap();
            run_contract_suite(&engine);
        }

        // Reopen from disk and verify state & undo stack survived drop
        let reopened = BimEngine::open_sqlite(&db_path).unwrap();
        let snap = reopened.get_snapshot("house-1").unwrap();
        assert_eq!(snap.revision, 6);
        assert!(snap.entities.contains_key("wall:3"));
        let u = reopened
            .undo("house-1", "req-after-reopen", 6, "user")
            .unwrap();
        assert!(matches!(
            u,
            CommitResult::Committed {
                change_set: ChangeSet { revision: 7, .. },
                ..
            }
        ));
        assert!(!reopened
            .get_snapshot("house-1")
            .unwrap()
            .entities
            .contains_key("wall:3"));
    }

    fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: Vec::new(),
        })
    }

    fn full_v02_entities() -> Vec<Entity> {
        vec![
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
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:wall".into(),
                name: "Wall 200".into(),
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
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:slab".into(),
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
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:roof".into(),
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
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:mull".into(),
                name: "Mullion".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Mullion,
                profile: Profile2::Rect {
                    width: 0.06,
                    height: 0.12,
                },
                material_id: "mat:concrete".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
            Entity::ProfileType(ProfileTypeEntity {
                id: "prof:rail".into(),
                name: "Rail".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Railing,
                profile: Profile2::Circle { radius: 0.025 },
                material_id: "mat:concrete".into(),
                roughness_m: None,
                insulation_material_id: None,
            }),
            Entity::OpeningType(OpeningTypeEntity {
                id: "otype:door".into(),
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
                family_type_id: None,
                fire_rating: None,
                u_value_wm2k: None,
                acoustic_rw_db: None,
            }),
            Entity::CurtainWallType(CurtainWallTypeEntity {
                id: "cwtype:1".into(),
                name: "CW".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                u_grid: GridLayoutRule::FixedDistance { spacing: 1.5 },
                v_grid: GridLayoutRule::FixedCount { count: 2 },
                mullion_profile_id: "prof:mull".into(),
                transom_profile_id: "prof:mull".into(),
                panel_assembly_id: "asm:wall".into(),
            }),
            Entity::StairType(StairTypeEntity {
                id: "sttype:1".into(),
                name: "Stair".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                construction: StairConstruction::Monolithic,
                min_tread: 0.28,
                max_riser: 0.18,
                waist_thickness: 0.18,
                material_id: "mat:concrete".into(),
                default_railing_profile_id: Some("prof:rail".into()),
            }),
            Entity::Building(BuildingEntity {
                id: "bldg:1".into(),
                name: "Complex".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Section(SectionEntity {
                id: "sect:1".into(),
                name: "Section 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                section_code: Some("S1".into()),
            }),
            Entity::GridAxis(GridAxisEntity {
                id: "grid:a".into(),
                name: "A".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                curve: Curve2::line([0.0, 0.0], [0.0, 10.0]),
            }),
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "Level 1".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            Entity::Storey(StoreyEntity {
                id: "storey:2".into(),
                name: "Level 2".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                elevation: 3.0,
                height: 3.0,
                kind: StoreyKind::Typical,
            }),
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
                geometry: rect_region(0.2, 0.2, 5.8, 3.8),
                base_offset: 0.0,
                height: 2.75,
                unheated: false,
            }),
            Entity::Zone(ZoneEntity {
                id: "zone:1".into(),
                name: "Apt 1".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                kind: ZoneKind::Apartment,
                space_ids: vec!["space:1".into()],
                unit_code: Some("A1".into()),
                color: Some("#FFEEAA".into()),
            }),
            Entity::Shaft(ShaftEntity {
                id: "shaft:1".into(),
                name: "Core Shaft".into(),
                parent: Some("sect:1".into()),
                meta: EntityMeta::default(),
                geometry: rect_region(6.0, 1.0, 8.0, 3.0),
                base_storey_id: "storey:1".into(),
                base_offset: -0.2,
                top_storey_id: "storey:2".into(),
                top_offset: 3.0,
            }),
            Entity::Wall(WallEntity {
                id: "wall:1".into(),
                name: "South Wall".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta {
                    mark: Some("W-01".into()),
                    ..EntityMeta::default()
                },
                type_id: "asm:wall".into(),
                curve: Curve2::line([0.0, 0.0], [10.0, 0.0]),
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
            Entity::Opening(OpeningEntity {
                id: "open:1".into(),
                name: "Door".into(),
                parent: Some("wall:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: Some("otype:door".into()),
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 2.0,
                    sill_height: 0.0,
                    width: 0.9,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: false,
            }),
            Entity::Slab(SlabEntity {
                id: "slab:1".into(),
                name: "Ground Slab".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:slab".into(),
                kind: SlabKind::Floor,
                geometry: rect_region(0.0, 0.0, 10.0, 8.0),
                elevation_offset: 0.0,
                slope: None,
                structural: true,
            }),
            Entity::Roof(RoofEntity {
                id: "roof:1".into(),
                name: "Roof".into(),
                parent: Some("storey:2".into()),
                meta: EntityMeta::default(),
                type_id: "asm:roof".into(),
                elevation_offset: 3.0,
                form: RoofForm::Footprint {
                    geometry: rect_region(0.0, 0.0, 10.0, 8.0),
                    default_slope_rad: 0.3,
                    default_overhang: 0.4,
                    edge_overrides: Vec::new(),
                },
            }),
            Entity::CurtainWall(CurtainWallEntity {
                id: "cw:1".into(),
                name: "Facade".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "cwtype:1".into(),
                curve: Curve2::line([10.0, 0.0], [10.0, 5.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                overrides: Default::default(),
            }),
            Entity::Stair(StairEntity {
                id: "stair:1".into(),
                name: "Stair 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "sttype:1".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                parts: vec![StairPart::Flight {
                    path: Curve2::line([2.0, 2.0], [6.0, 2.0]),
                    width: 1.2,
                    riser_count: 16,
                    start_z: 0.0,
                    end_z: 3.0,
                }],
            }),
            Entity::Ramp(RampEntity {
                id: "ramp:1".into(),
                name: "Ramp 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:slab".into(),
                base_offset: -0.5,
                parts: vec![RampPart::Run {
                    path: Curve2::line([0.0, -2.0], [5.0, -2.0]),
                    width: 1.2,
                    start_z: -0.5,
                    end_z: 0.0,
                }],
                max_allowed_slope: Some(0.1),
            }),
            Entity::Railing(RailingEntity {
                id: "rail:1".into(),
                name: "Rail 1".into(),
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
            Entity::Column(ColumnEntity {
                id: "col:1".into(),
                name: "Col 1".into(),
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
                span: VerticalSpan::ToStorey {
                    top_storey_id: "storey:2".into(),
                    top_offset: -0.25,
                },
                structural: true,
                room_bounding: true,
            }),
            Entity::Member(MemberEntity {
                id: "mem:1".into(),
                name: "Beam 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "prof:col".into(),
                role: MemberRole::Beam,
                curve: Curve3::line([0.0, 0.0, 2.75], [6.0, 0.0, 2.75]),
                roll_rad: 0.0,
                justify: SectionJustify::Top,
                start_setback: 0.2,
                end_setback: 0.2,
                join_policy: JoinPolicy::Auto,
            }),
            Entity::Footing(FootingEntity {
                id: "foot:1".into(),
                name: "Footing 1".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                kind: FootingKind::Pad,
                type_id: "prof:col".into(),
                elevation_offset: -0.25,
                geometry: FootingGeometry::Point {
                    at: [0.0, 0.0],
                    rotation_z: 0.0,
                    depth: 0.6,
                },
            }),
        ]
    }

    #[test]
    fn gross_area_clips_each_slab_in_its_frame_and_active_phase() {
        use bimbo_schema::{validate_model, BimboModel, PhaseEntity, PhaseKind, PhaseSpan};
        let mut model = BimboModel::empty_site("site:main", "Area test");
        let mut entities = full_v02_entities();
        for entity in &mut entities {
            if let Entity::Section(section) = entity {
                section.placement = Placement2 {
                    position: [100.0, 200.0, 7.0],
                    rotation_z: std::f64::consts::FRAC_PI_2,
                };
            }
        }
        for (id, order) in [("before", 0), ("after", 1)] {
            entities.push(Entity::Phase(PhaseEntity {
                id: id.into(),
                name: id.into(),
                parent: Some("site:main".into()),
                meta: Default::default(),
                order,
                kind: PhaseKind::Stage,
            }));
        }
        // In the rotated section the building shaft spans [7,12] x [1,3].
        // It overlaps the original shaft by 2 m² and extends beyond the slab.
        entities.push(Entity::Shaft(ShaftEntity {
            id: "shared".into(),
            name: "Shared".into(),
            parent: Some("bldg:1".into()),
            meta: EntityMeta {
                phase: Some(PhaseSpan {
                    created_phase_id: "after".into(),
                    demolished_phase_id: None,
                }),
                ..Default::default()
            },
            geometry: rect_region(97.0, 207.0, 99.0, 212.0),
            base_storey_id: "storey:1".into(),
            top_storey_id: "storey:2".into(),
            base_offset: -1.0,
            top_offset: 0.0,
        }));
        // A service void crosses the lower part of the 250 mm slab, but
        // does not reach the storey's nominal vertical range.
        entities.push(Entity::Shaft(ShaftEntity {
            id: "below".into(),
            name: "Below".into(),
            parent: Some("sect:1".into()),
            meta: Default::default(),
            geometry: rect_region(4.0, 1.0, 5.0, 2.0),
            base_storey_id: "storey:1".into(),
            top_storey_id: "storey:1".into(),
            base_offset: -0.5,
            top_offset: -0.1,
        }));
        entities.push(Entity::Slab(SlabEntity {
            id: "remote".into(),
            name: "Remote".into(),
            parent: Some("storey:1".into()),
            type_id: "asm:slab".into(),
            kind: SlabKind::Floor,
            meta: Default::default(),
            geometry: rect_region(20.0, 0.0, 22.0, 2.0),
            elevation_offset: 0.0,
            slope: None,
            structural: true,
        }));
        entities.push(Entity::Opening(OpeningEntity {
            id: "hatch".into(),
            name: "Hatch".into(),
            parent: Some("slab:1".into()),
            type_id: None,
            kind: OpeningKind::Void,
            meta: Default::default(),
            placement: OpeningPlacement::Planar {
                geometry: rect_region(1.0, 1.0, 2.0, 2.0),
            },
            flip_facing: false,
            flip_hand: false,
        }));
        for entity in entities {
            model.entities.insert(entity.id().into(), Arc::new(entity));
        }
        assert_eq!(validate_model(&model), Ok(()));
        let area = |phase| compute_quantities("test", &model, phase).total_gross_floor_area_m2;
        assert!((area(Some("before")) - 79.0).abs() < 1e-8);
        assert!((area(Some("after")) - 75.0).abs() < 1e-8);
        assert!(dependent_entity_ids(&model, ["below"]).contains("slab:1"));
        if let Entity::Shaft(shaft) = Arc::make_mut(model.entities.get_mut("below").unwrap()) {
            shaft.top_offset = -0.3;
        }
        assert_eq!(validate_model(&model), Ok(()));
        assert!(
            (compute_quantities("test", &model, None).total_gross_floor_area_m2 - 76.0).abs()
                < 1e-8
        );
    }

    #[test]
    fn design_impacts_snapshots_stacks_and_tolerances() {
        use crate::design::{analyze, query_document, DesignQuery};
        use serde_json::json;
        let engine = BimEngine::in_memory();
        engine.create_document(Some("d".into()), "Design").unwrap();
        engine
            .commit_patch(
                "d",
                "seed",
                replace_tx("seed", 0, full_v02_entities()),
                CommitMetadata::default(),
            )
            .unwrap();
        let base = engine.get_snapshot("d").unwrap();
        let Entity::Column(mut column) = base.entities["col:1"].as_ref().clone() else {
            panic!()
        };
        column.id = "col:2".into();
        column.parent = Some("storey:2".into());
        column.span = VerticalSpan::Fixed { height: 3. };
        column.base = [0.02, 0.];
        let Entity::Opening(mut door) = base.entities["open:1"].as_ref().clone() else {
            panic!()
        };
        door.name = "=SUM(1)".into();
        let res = engine
            .commit_patch(
                "d",
                "update",
                replace_tx(
                    "update",
                    1,
                    vec![Entity::Column(column), Entity::Opening(door)],
                ),
                CommitMetadata::default(),
            )
            .unwrap();
        assert!(matches!(res, CommitResult::Committed { .. }));
        let query = |value| -> DesignQuery { serde_json::from_value(value).unwrap() };
        let test = |value| query_document(&engine, "d", &query(value)).unwrap();
        let diff = test(
            json!({"action":"compare","baseRevision":1,"from":"storey:1","to":"storey:1","layer":"openings"}),
        );
        assert_eq!(diff["pairs"][0]["status"], "fields");
        assert_eq!(diff["left"][0]["name"], "Door");
        let delta = test(json!({"action":"vertical"}));
        assert_eq!(delta["rows"][0]["deltaMm"], 20.);
        assert_eq!(
            test(json!({"action":"vertical","toleranceMm":25}))["rows"],
            json!([])
        );
        assert!(
            test(json!({"action":"impact","entity":"mat:concrete"}))["after"]["down"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == "open:1")
        );
        let head = engine.get_snapshot("d").unwrap();
        let rows = crate::design::schedule_rows(&head, None);
        assert!(crate::design::schedule_csv(&rows).contains("'=SUM(1)"));
        assert!(rows
            .iter()
            .any(|r| r.group == "materials" && r.quantity > 0.));
        assert!(analyze(
            None,
            &head,
            &query(json!({"action":"vertical","toleranceMm":-1}))
        )
        .is_err());
        assert!(query_document(&engine, "d", &query(json!({"revision":3}))).is_err());
        assert_eq!(test(json!({"revision":1}))["revision"], 1);
    }

    #[test]
    fn v02_summary_query_filters_inspect_and_dependents() {
        let engine = BimEngine::in_memory();
        engine
            .create_document(Some("v02".into()), "V02 Complex")
            .unwrap();
        let tx = replace_tx("req-v02", 0, full_v02_entities());
        let res = engine
            .commit_patch("v02", "req-v02", tx, CommitMetadata::default())
            .unwrap();
        assert!(matches!(res, CommitResult::Committed { .. }));

        // Summary covers all 25 entity types + sections/zones
        let summary = engine.summary("v02").unwrap();
        assert_eq!(summary.counts_by_type.len(), 25);
        assert_eq!(summary.section_count, 1);
        assert_eq!(summary.zone_count, 1);
        assert_eq!(summary.buildings[0].sections.len(), 1);
        assert_eq!(summary.buildings[0].sections[0].storeys.len(), 2);
        assert_eq!(summary.buildings[0].storeys.len(), 2);

        // QueryFilter: section_id, zone_id, mark, structural_only
        let q_sec = engine
            .query(
                "v02",
                &QueryFilter {
                    section_id: Some("sect:1".into()),
                    types: Some(vec![EntityType::Storey]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q_sec.total, 2);

        let q_zone = engine
            .query(
                "v02",
                &QueryFilter {
                    zone_id: Some("zone:1".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q_zone.total, 1);
        assert_eq!(q_zone.items[0]["id"], "space:1");

        let q_mark = engine
            .query(
                "v02",
                &QueryFilter {
                    mark: Some("W-01".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q_mark.total, 1);
        assert_eq!(q_mark.items[0]["id"], "wall:1");

        let q_struct = engine
            .query(
                "v02",
                &QueryFilter {
                    structural_only: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        // Wall(structural), Slab(structural), Column(structural), Member, Footing = 5
        assert_eq!(q_struct.total, 5);

        // Inspect on AssemblyType and ProfileType
        let insp_asm = engine
            .inspect(
                "v02",
                "asm:wall",
                &InspectOptions {
                    include_instances: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert!(insp_asm.instance_ids.contains(&"wall:1".to_owned()));

        let insp_prof = engine
            .inspect(
                "v02",
                "prof:col",
                &InspectOptions {
                    include_instances: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(insp_prof.instance_ids.len(), 3); // col:1, mem:1, foot:1

        // dependent_entity_ids when storey:2 changes -> includes wall:1 (ToStorey) + open:1 + col:1 + roof:1 + shaft:1
        let snap = engine.get_snapshot("v02").unwrap();
        let deps_storey2 = dependent_entity_ids(&snap, ["storey:2"]);
        assert!(deps_storey2.contains("wall:1"));
        assert!(deps_storey2.contains("col:1"));
        assert!(deps_storey2.contains("open:1"));
        assert!(deps_storey2.contains("roof:1"));
        assert!(deps_storey2.contains("shaft:1"));
        assert!(deps_storey2.contains("slab:1")); // affected through shaft:1

        // dependent_entity_ids when shaft:1 changes -> includes slab:1 on intersected storey:1
        let deps_shaft = dependent_entity_ids(&snap, ["shaft:1"]);
        assert!(deps_shaft.contains("slab:1"));
    }

    #[test]
    fn import_json_with_migration_upgrades_v01_document() {
        let legacy_v01 = json!({
            "format": "bimbo",
            "version": "0.1.0",
            "revision": 3,
            "roots": ["site:main"],
            "entities": {
                "site:main": {
                    "id": "site:main",
                    "type": "Site",
                    "name": "Legacy Site",
                    "parent": null,
                    "world": null,
                    "boundary": null
                },
                "mat:1": {
                    "id": "mat:1",
                    "type": "Material",
                    "name": "Concrete",
                    "parent": "site:main",
                    "category": "concrete",
                    "color": "#BFBFBF",
                    "opacity": 1.0,
                    "densityKgM3": 2400.0
                },
                "wt:1": {
                    "id": "wt:1",
                    "type": "WallType",
                    "name": "W200",
                    "parent": "site:main",
                    "layers": [{"materialId": "mat:1", "thickness": 0.2, "role": "structure"}]
                },
                "bldg:1": {
                    "id": "bldg:1",
                    "type": "Building",
                    "name": "House",
                    "parent": "site:main",
                    "placement": {"position": [0.0, 0.0, 0.0], "rotationZ": 0.0}
                },
                "st:1": {
                    "id": "st:1",
                    "type": "Storey",
                    "name": "Ground",
                    "parent": "bldg:1",
                    "elevation": 0.0,
                    "height": 3.0
                },
                "wall:1": {
                    "id": "wall:1",
                    "type": "Wall",
                    "name": "South",
                    "parent": "st:1",
                    "typeId": "wt:1",
                    "start": [0.0, 0.0],
                    "end": [5.0, 0.0],
                    "baseOffset": 0.0,
                    "height": 3.0,
                    "alignment": "center"
                }
            }
        });
        let legacy_str = serde_json::to_string(&legacy_v01).unwrap();
        let engine = BimEngine::in_memory();

        // Without auto_migrate, v0.1.0 fails to deserialize as v0.2.0
        assert!(engine
            .import_json(Some("legacy-fail".into()), &legacy_str)
            .is_err());

        // With auto_migrate = true, v0.1.0 migrates cleanly to v0.2.0
        let summary = engine
            .import_json_with_migration(Some("legacy-ok".into()), &legacy_str, true)
            .unwrap();
        assert_eq!(summary.id, "legacy-ok");
        assert_eq!(summary.name, "Legacy Site");
        let snap = engine.get_snapshot("legacy-ok").unwrap();
        assert_eq!(snap.version, bimbo_schema::BIMBO_VERSION);
        assert!(matches!(
            snap.entities["wt:1"].as_ref(),
            Entity::AssemblyType(_)
        ));
    }

    fn run_asset_store_contract(engine: &BimEngine) {
        // Invalid empty / bad glb rejected
        assert!(engine.put_asset("glb", &[]).is_err());
        assert!(engine.put_asset("glb", b"NOTGLTF").is_err());

        // Valid GLB upload & idempotent deduplication
        let glb_a = b"glTF\x02\x00\x00\x00\x14\x00\x00\x00dummy-glb-mesh";
        let sha_a = engine.put_asset("GLB", glb_a).unwrap();
        let sha_a_dup = engine.put_asset("glb", glb_a).unwrap();
        assert_eq!(sha_a, sha_a_dup);
        assert_eq!(sha_a.len(), 64);

        let fetched = engine.get_asset(&sha_a).unwrap().unwrap();
        assert_eq!(fetched.sha256, sha_a);
        assert_eq!(fetched.format, "glb");
        assert_eq!(fetched.data, glb_a);

        // Missing sha returns None
        let missing_sha = "f".repeat(64);
        assert!(engine.get_asset(&missing_sha).unwrap().is_none());

        // Document referencing uploaded mesh asset + missing roof freeform asset
        let glb_b = b"glTF\x02\x00\x00\x00unreferenced-temp";
        let sha_b = engine.put_asset("glb", glb_b).unwrap();

        engine
            .create_document(Some("v03-doc".into()), "V03 Test")
            .unwrap();
        let mut ents = base_building_entities(6.0);
        ents.push(Entity::FamilyType(FamilyTypeEntity {
            id: "ftype:chair".into(),
            name: "Chair".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            category: ComponentCategory::Furniture,
            hosting: HostingMode::Free,
            shape: ShapeAsset::MeshRef {
                sha256: sha_a.clone(),
                format: MeshFormat::Glb,
                bbox_min: [-0.3, -0.3, 0.0],
                bbox_max: [0.3, 0.3, 0.9],
            },
            connectors: vec![ConnectorDef {
                id: "pwr".into(),
                position: [0.0, 0.0, 0.1],
                direction: [0.0, 0.0, 1.0],
                domain: MepDomain::Power,
                flow: FlowDirection::In,
                profile: Profile2::Circle { radius: 0.02 },
                rated_specs: None,
            }],
            allow_scale_override: true,
            ifc_class_hint: None,
        }));
        ents.push(Entity::FamilyType(FamilyTypeEntity {
            id: "ftype:thermostat".into(),
            name: "Thermostat".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            category: ComponentCategory::Sensor,
            hosting: HostingMode::WallFace,
            shape: ShapeAsset::Primitives {
                items: vec![SolidPrim::Box {
                    min: [-0.05, 0.0, -0.05],
                    max: [0.05, 0.03, 0.05],
                    material_id: Some("mat:c".into()),
                }],
            },
            connectors: Vec::new(),
            allow_scale_override: false,
            ifc_class_hint: None,
        }));
        ents.push(Entity::FamilyInstance(FamilyInstanceEntity {
            id: "fi:chair1".into(),
            name: "Chair 1".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta {
                mark: Some("CH-1".into()),
                ..EntityMeta::default()
            },
            type_id: "ftype:chair".into(),
            placement: HostPlacement::Free {
                placement: Placement3 {
                    position: [2.0, 2.0, 0.0],
                    rotation: quat_identity(),
                },
            },
            mirrored: false,
            material_override_id: None,
            scale: None,
        }));
        ents.push(Entity::FamilyInstance(FamilyInstanceEntity {
            id: "fi:therm1".into(),
            name: "Thermostat 1".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            type_id: "ftype:thermostat".into(),
            placement: HostPlacement::WallFace {
                wall_id: "wall:1".into(),
                offset_along_curve: 2.0,
                elevation_from_base: 1.5,
                side: WallSide::Left,
                rotation_in_plane: 0.0,
            },
            mirrored: false,
            material_override_id: None,
            scale: None,
        }));
        ents.push(Entity::AssemblyType(AssemblyTypeEntity {
            id: "asm:roof".into(),
            name: "Roof".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            usage: AssemblyUsage::Roof,
            layers: vec![MaterialLayer {
                material_id: "mat:c".into(),
                thickness: 0.2,
                role: LayerRole::Structure,
            }],
            fire_rating: None,
            acoustic_rw_db: None,
        }));
        ents.push(Entity::Roof(RoofEntity {
            id: "roof:free".into(),
            name: "Freeform Canopy".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            type_id: "asm:roof".into(),
            elevation_offset: 3.0,
            form: RoofForm::Freeform {
                shape: ShapeAsset::MeshRef {
                    sha256: missing_sha.clone(),
                    format: MeshFormat::Glb,
                    bbox_min: [-1.0, -1.0, 0.0],
                    bbox_max: [1.0, 1.0, 0.5],
                },
            },
        }));

        let res = engine
            .commit_patch(
                "v03-doc",
                "req-v03",
                replace_tx("req-v03", 0, ents),
                CommitMetadata::default(),
            )
            .unwrap();
        assert!(matches!(res, CommitResult::Committed { .. }));

        // find_missing_assets finds missing_sha but not sha_a
        let missing = engine.find_missing_assets_for_doc("v03-doc").unwrap();
        assert_eq!(missing, vec![missing_sha]);

        // summary, inspect, query, dependent_entity_ids on v0.3
        let summary = engine.summary("v03-doc").unwrap();
        assert_eq!(
            summary.counts_by_type.get(&EntityType::FamilyType),
            Some(&2)
        );
        assert_eq!(
            summary.counts_by_type.get(&EntityType::FamilyInstance),
            Some(&2)
        );
        let insp = engine
            .inspect(
                "v03-doc",
                "ftype:chair",
                &InspectOptions {
                    include_instances: true,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(insp.instance_ids, vec!["fi:chair1"]);

        let snap = engine.get_snapshot("v03-doc").unwrap();
        let deps = dependent_entity_ids(&snap, ["wall:1"]);
        assert!(deps.contains("fi:therm1"));

        // gc_unreferenced_assets removes sha_b and retains sha_a
        let deleted = engine.gc_unreferenced_assets().unwrap();
        assert_eq!(deleted, 1);
        assert!(engine.get_asset(&sha_a).unwrap().is_some());
        assert!(engine.get_asset(&sha_b).unwrap().is_none());
    }

    #[test]
    fn asset_store_contract_memory_and_sqlite() {
        let mem = BimEngine::in_memory();
        run_asset_store_contract(&mem);

        let dir = tempdir().unwrap();
        let sql = BimEngine::open_sqlite(dir.path().join("assets.db")).unwrap();
        run_asset_store_contract(&sql);
    }

    #[test]
    fn bvh_clash_detection_and_mep_trace() {
        use bimbo_schema::{
            ConnectorSpecs, MepNodeEntity, MepNodeKind, MepSegmentEntity, MepSegmentKind,
            MepSystemEntity, MepSystemSpecs, PortRef,
        };

        let engine = BimEngine::in_memory();
        engine
            .create_document(Some("mep".into()), "MEP Clash")
            .unwrap();

        let mut ents = base_building_entities(10.0);
        // Opening in wall:1 at x = 2.0..3.0, z = 0.0..2.1 (door/sleeve)
        ents.push(Entity::Opening(OpeningEntity {
            id: "open:sleeve".into(),
            name: "Pipe Sleeve".into(),
            parent: Some("wall:1".into()),
            meta: EntityMeta::default(),
            kind: OpeningKind::Door,
            type_id: None,
            placement: OpeningPlacement::Wall {
                offset_along_axis: 2.0,
                sill_height: 0.0,
                width: 1.0,
                height: 2.1,
            },
            flip_facing: false,
            flip_hand: false,
        }));
        // Structural I-beam/steel beam across y=2.0 at z=2.5 (width/height 0.3x0.3)
        ents.push(Entity::ProfileType(ProfileTypeEntity {
            id: "prof:beam".into(),
            name: "Beam 300".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            usage: ProfileUsage::Structural,
            profile: Profile2::Rect {
                width: 0.3,
                height: 0.3,
            },
            material_id: "mat:c".into(),
            roughness_m: None,
            insulation_material_id: None,
        }));
        ents.push(Entity::Member(MemberEntity {
            id: "beam:1".into(),
            name: "Main Beam".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            type_id: "prof:beam".into(),
            role: MemberRole::Beam,
            curve: Curve3::Line {
                start: [1.0, 2.0, 2.5],
                end: [8.0, 2.0, 2.5],
            },
            roll_rad: 0.0,
            justify: SectionJustify::Center,
            start_setback: 0.0,
            end_setback: 0.0,
            join_policy: JoinPolicy::Auto,
        }));
        ents.push(Entity::ProfileType(ProfileTypeEntity {
            id: "prof:pipe50".into(),
            name: "DN50".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            usage: ProfileUsage::Pipe,
            profile: Profile2::Circle { radius: 0.05 },
            material_id: "mat:c".into(),
            roughness_m: None,
            insulation_material_id: None,
        }));
        ents.push(Entity::FamilyType(FamilyTypeEntity {
            id: "ftype:valve".into(),
            name: "Valve".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            category: ComponentCategory::Valve,
            hosting: HostingMode::Inline,
            shape: ShapeAsset::Primitives {
                items: vec![SolidPrim::Box {
                    min: [-0.08, -0.08, -0.08],
                    max: [0.08, 0.08, 0.08],
                    material_id: Some("mat:c".into()),
                }],
            },
            connectors: Vec::new(),
            allow_scale_override: false,
            ifc_class_hint: None,
        }));
        ents.push(Entity::FamilyType(FamilyTypeEntity {
            id: "ftype:pump".into(),
            name: "Pump".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            category: ComponentCategory::PlumbingEquipment,
            hosting: HostingMode::Free,
            shape: ShapeAsset::Primitives {
                items: vec![SolidPrim::Box {
                    min: [-0.25, -0.25, 0.0],
                    max: [0.25, 0.25, 0.5],
                    material_id: Some("mat:c".into()),
                }],
            },
            connectors: vec![ConnectorDef {
                id: "outlet".into(),
                position: [0.0, 0.25, 0.25],
                direction: [0.0, 1.0, 0.0],
                domain: MepDomain::ColdWater,
                flow: FlowDirection::Out,
                profile: Profile2::Circle { radius: 0.05 },
                rated_specs: Some(ConnectorSpecs::Fluid {
                    design_flow_m3s: Some(0.002),
                    nominal_pressure_pa: None,
                }),
            }],
            allow_scale_override: false,
            ifc_class_hint: None,
        }));
        ents.push(Entity::FamilyInstance(FamilyInstanceEntity {
            id: "fi:pump1".into(),
            name: "Booster Pump".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            type_id: "ftype:pump".into(),
            placement: HostPlacement::Free {
                placement: Placement3 {
                    position: [2.5, -1.25, 0.75],
                    rotation: quat_identity(),
                },
            },
            mirrored: false,
            material_override_id: None,
            scale: None,
        }));
        ents.push(Entity::MepSystem(MepSystemEntity {
            id: "sys:cw".into(),
            name: "Cold Water".into(),
            parent: Some("bldg:1".into()),
            meta: EntityMeta::default(),
            domain: MepDomain::ColdWater,
            color: "#1E88E5".into(),
            source_instance_id: Some("fi:pump1".into()),
            specs: Some(MepSystemSpecs::Fluid {
                medium: "water".into(),
                design_temp_c: Some(15.0),
                design_pressure_pa: Some(400_000.0),
                min_slope: None,
            }),
        }));
        // Pipe 1: pump outlet (2.5, -1.0, 1.0) through wall opening at x=2.5, z=1.0 -> (2.5, 2.0, 1.0)
        // Pipe 2: incident riser up from (2.5, 2.0, 1.0) to (2.5, 2.0, 3.0) -> intersects beam:1 at z=2.5!
        ents.push(Entity::MepNode(MepNodeEntity {
            id: "node:1".into(),
            name: "Pump Port".into(),
            parent: Some("sys:cw".into()),
            meta: EntityMeta::default(),
            position: [2.5, -1.0, 1.0],
            kind: MepNodeKind::Port,
            storey_id: Some("st:1".into()),
            port_ref: Some(PortRef {
                instance_id: "fi:pump1".into(),
                connector_id: "outlet".into(),
            }),
            fitting_instance_id: None,
        }));
        ents.push(Entity::MepNode(MepNodeEntity {
            id: "node:2".into(),
            name: "Elbow".into(),
            parent: Some("sys:cw".into()),
            meta: EntityMeta::default(),
            position: [2.5, 2.0, 1.0],
            kind: MepNodeKind::Elbow,
            storey_id: Some("st:1".into()),
            port_ref: None,
            fitting_instance_id: None,
        }));
        ents.push(Entity::MepNode(MepNodeEntity {
            id: "node:3".into(),
            name: "Top".into(),
            parent: Some("sys:cw".into()),
            meta: EntityMeta::default(),
            position: [2.5, 2.0, 3.0],
            kind: MepNodeKind::Cap,
            storey_id: Some("st:1".into()),
            port_ref: None,
            fitting_instance_id: None,
        }));
        ents.push(Entity::MepSegment(MepSegmentEntity {
            id: "seg:1".into(),
            name: "Run".into(),
            parent: Some("sys:cw".into()),
            meta: EntityMeta::default(),
            kind: MepSegmentKind::Pipe,
            type_id: "prof:pipe50".into(),
            start_node_id: "node:1".into(),
            end_node_id: "node:2".into(),
            mid_point: None,
            roll_rad: 0.0,
            insulation_thickness: None,
            hosted_in_carrier_id: None,
        }));
        ents.push(Entity::MepSegment(MepSegmentEntity {
            id: "seg:2".into(),
            name: "Riser".into(),
            parent: Some("sys:cw".into()),
            meta: EntityMeta::default(),
            kind: MepSegmentKind::Pipe,
            type_id: "prof:pipe50".into(),
            start_node_id: "node:2".into(),
            end_node_id: "node:3".into(),
            mid_point: None,
            roll_rad: 0.0,
            insulation_thickness: None,
            hosted_in_carrier_id: None,
        }));
        ents.push(Entity::FamilyInstance(FamilyInstanceEntity {
            id: "fi:valve1".into(),
            name: "Shutoff Valve".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            type_id: "ftype:valve".into(),
            placement: HostPlacement::Inline {
                segment_id: "seg:1".into(),
                param_t: 0.15,
                roll_rad: 0.0,
            },
            mirrored: false,
            material_override_id: None,
            scale: None,
        }));

        let res = engine
            .commit_patch(
                "mep",
                "req-mep",
                replace_tx("req-mep", 0, ents),
                CommitMetadata::default(),
            )
            .unwrap();
        assert!(matches!(res, CommitResult::Committed { .. }), "{res:?}");

        let clashes = engine.detect_clashes("mep", 0.0).unwrap();
        // Should detect ONLY seg:2 vs beam:1!
        // seg:1 through wall:1 opening, seg:1 vs seg:2 (shared node:2), seg:1 vs fi:valve1 (inline), seg:1 vs fi:pump1 (port) MUST NOT clash!
        assert_eq!(clashes.len(), 1, "unexpected clashes: {clashes:?}");
        assert_eq!(clashes[0].kind, ClashKind::MepStructural);
        assert_eq!(clashes[0].entity_a, "seg:2");
        assert_eq!(clashes[0].entity_b, "beam:1");
        assert!(clashes[0].penetration_m > 0.04);

        // The same round profile passing through a sleeve as a conduit
        // must clear the wall even away from the wall midpoint.
        let mut round = engine.get_snapshot("mep").unwrap();
        if let Entity::MepSegment(seg) = Arc::make_mut(round.entities.get_mut("seg:1").unwrap()) {
            seg.kind = MepSegmentKind::Conduit;
        }
        let reports = crate::clash::detect_clashes(&round, 0.0);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert_eq!(reports[0].entity_b, "beam:1");
        let trace = engine.trace_mep_system("mep", "sys:cw").unwrap();
        assert!(trace.is_connected);
        assert_eq!(trace.component_count, 1);
        assert_eq!(trace.node_count, 3);
        assert_eq!(trace.segment_count, 2);
        assert!((trace.total_length_m - 5.0).abs() < 1e-6);
        assert_eq!(trace.terminal_node_ids, vec!["node:1", "node:3"]);

        // Query by system_id & domain
        let q_sys = engine
            .query(
                "mep",
                &EntityQuery {
                    system_id: Some("sys:cw".into()),
                    domain: Some(MepDomain::ColdWater),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q_sys.total, 7); // 3 nodes + 2 segments + fi:valve1 + fi:pump1

        // Dependent entity IDs for node:2 -> seg:1, seg:2, fi:valve1
        let snap = engine.get_snapshot("mep").unwrap();
        let report = coordination_report(&snap, None).unwrap();
        let water = &report.systems[0];
        assert_eq!(report.structural_ids, ["beam:1"]);
        assert_eq!(water.equipment_ids, ["fi:pump1", "fi:valve1"]);
        assert_eq!(water.source_instance_id.as_deref(), Some("fi:pump1"));
        assert_eq!(water.connected_components, trace.connected_components);
        assert_eq!(water.runs[0].name, "DN50");
        assert_eq!(water.runs[0].count, 2);
        assert_eq!(water.runs[0].length_m, trace.total_length_m);
        assert!(water.open_end_ids.is_empty());
        let ends = dependent_entity_ids(&snap, ["seg:1"]);
        assert!(ends.contains("node:1") && ends.contains("node:2"));
        assert!(!ends.contains("seg:2"));
        let deps = dependent_entity_ids(&snap, ["node:2"]);
        assert!(deps.contains("seg:1"));
        assert!(deps.contains("seg:2"));
        assert!(deps.contains("fi:valve1"));
    }

    #[test]
    fn v05_phase_filtering_quantities_dependents_and_migration() {
        use bimbo_schema::{
            CoveringEntity, CoveringKind, CoveringSurface, Discipline, GroupEntity, GroupKind,
            LinearArray, MassEntity, MassForm, MassOperation, MassUsage, ModelLinkEntity,
            PhaseEntity, PhaseKind, PhaseSpan, RebarSpec, ReinforcementEntity, WallSide,
        };

        let engine = BimEngine::in_memory();
        engine
            .create_document(Some("v05".into()), "V05 Lifecycle")
            .unwrap();

        let mut ents = base_building_entities(10.0);
        // Steel material for rebar (7850 kg/m3)
        ents.push(Entity::Material(MaterialEntity {
            id: "mat:steel".into(),
            name: "Rebar Steel".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            category: MaterialCategory::Steel,
            color: "#607D8B".into(),
            opacity: 1.0,
            density_kg_m3: Some(7850.0),
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: Some("B500B".into()),
        }));
        ents.push(Entity::AssemblyType(AssemblyTypeEntity {
            id: "asm:floor".into(),
            name: "Floor 200".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            usage: AssemblyUsage::Slab,
            layers: vec![MaterialLayer {
                material_id: "mat:c".into(),
                thickness: 0.2,
                role: LayerRole::Structure,
            }],
            fire_rating: None,
            acoustic_rw_db: None,
        }));
        ents.push(Entity::AssemblyType(AssemblyTypeEntity {
            id: "asm:cov".into(),
            name: "Tile Finish".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            usage: AssemblyUsage::Covering,
            layers: vec![MaterialLayer {
                material_id: "mat:c".into(),
                thickness: 0.02,
                role: LayerRole::Finish,
            }],
            fire_rating: None,
            acoustic_rw_db: None,
        }));
        // Phases: Existing (order 1) -> NewConstruction (order 2)
        ents.push(Entity::Phase(PhaseEntity {
            id: "ph:1".into(),
            name: "Existing".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            order: 1,
            kind: PhaseKind::Existing,
        }));
        ents.push(Entity::Phase(PhaseEntity {
            id: "ph:2".into(),
            name: "New Build".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            order: 2,
            kind: PhaseKind::NewConstruction,
        }));
        // Slab 1 (10x6 = 60 m2), existing & stays in ph:2
        ents.push(Entity::Slab(SlabEntity {
            id: "slab:1".into(),
            name: "Floor 1".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta {
                phase: Some(PhaseSpan {
                    created_phase_id: "ph:1".into(),
                    demolished_phase_id: None,
                }),
                ..EntityMeta::default()
            },
            type_id: "asm:floor".into(),
            kind: SlabKind::Floor,
            geometry: rect_region(0.0, 0.0, 10.0, 6.0),
            elevation_offset: 0.0,
            slope: None,
            structural: true,
        }));
        // Demolished wall in ph:2
        ents.push(Entity::Wall(WallEntity {
            id: "wall:old".into(),
            name: "Old Partition".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta {
                phase: Some(PhaseSpan {
                    created_phase_id: "ph:1".into(),
                    demolished_phase_id: Some("ph:2".into()),
                }),
                ..EntityMeta::default()
            },
            type_id: "wt:1".into(),
            curve: Curve2::line([2.0, 0.0], [2.0, 6.0]),
            base_offset: 0.0,
            span: VerticalSpan::Fixed { height: 3.0 },
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: JoinPolicy::Auto,
            slant_rad: 0.0,
        }));
        // New lofted Mass created in ph:2: 2x2 base -> 1x1 top, height 3.0 => volume 7.0 m3
        ents.push(Entity::Mass(MassEntity {
            id: "mass:1".into(),
            name: "Tower Loft".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta {
                phase: Some(PhaseSpan {
                    created_phase_id: "ph:2".into(),
                    demolished_phase_id: None,
                }),
                ..EntityMeta::default()
            },
            operation: MassOperation::Solid,
            usage: MassUsage::Residential,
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
        }));
        // Reinforcement BarSet in wall:1: 10 bars of 2.0m, diameter 0.02m -> mass = 10 * 2 * pi * 0.01^2 * 7850 kg
        ents.push(Entity::Reinforcement(ReinforcementEntity {
            id: "rebar:1".into(),
            name: "Wall Rebar".into(),
            parent: Some("wall:1".into()),
            meta: EntityMeta {
                phase: Some(PhaseSpan {
                    created_phase_id: "ph:2".into(),
                    demolished_phase_id: None,
                }),
                ..EntityMeta::default()
            },
            material_id: "mat:steel".into(),
            diameter: 0.02,
            grade: "B500B".into(),
            spec: RebarSpec::BarSet {
                path: vec![Curve3::Line {
                    start: [0.0, 0.0, 0.2],
                    end: [2.0, 0.0, 0.2],
                }],
                bend_radius: 0.04,
                distribution: Some(LinearArray {
                    direction: [1.0, 0.0, 0.0],
                    spacing: 0.2,
                    count: 10,
                }),
            },
        }));
        // Covering hosted on wall:1 + Group containing wall:1
        ents.push(Entity::Covering(CoveringEntity {
            id: "cov:1".into(),
            name: "Facade Cladding".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            type_id: "asm:cov".into(),
            kind: CoveringKind::Cladding,
            host_id: Some("wall:1".into()),
            surface: CoveringSurface::WallFace {
                wall_id: "wall:1".into(),
                side: WallSide::Left,
                u_start: 0.0,
                u_end: 5.0,
                z_start: 0.0,
                z_end: 3.0,
            },
        }));
        ents.push(Entity::Group(GroupEntity {
            id: "grp:1".into(),
            name: "Typical Core".into(),
            parent: Some("bldg:1".into()),
            meta: EntityMeta::default(),
            kind: GroupKind::Core,
            member_ids: vec!["wall:1".into()],
            template_key: Some("core-A".into()),
        }));
        ents.push(Entity::ModelLink(ModelLinkEntity {
            id: "link:mep".into(),
            name: "MEP Link".into(),
            parent: Some("site:main".into()),
            meta: EntityMeta::default(),
            uri: "file:///models/mep.bimbo.json".into(),
            discipline: Discipline::Mep,
            placement: Placement3 {
                position: [0.0, 0.0, 0.0],
                rotation: quat_identity(),
            },
            read_only: true,
            pinned_revision: Some(4),
        }));

        let res = engine
            .commit_patch(
                "v05",
                "req-v05",
                replace_tx("req-v05", 0, ents),
                CommitMetadata::default(),
            )
            .unwrap();
        assert!(matches!(res, CommitResult::Committed { .. }), "{res:?}");

        // Phase queries
        let q_ph1 = engine
            .query(
                "v05",
                &EntityQuery {
                    types: Some(vec![EntityType::Wall]),
                    as_of_phase_id: Some("ph:1".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q_ph1.total, 2); // wall:1 + wall:old
        let q_ph2 = engine
            .query(
                "v05",
                &EntityQuery {
                    types: Some(vec![EntityType::Wall]),
                    as_of_phase_id: Some("ph:2".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(q_ph2.total, 1); // wall:old demolished in ph:2

        // Quantities at ph:1 vs ph:2
        let qty1 = engine.compute_quantities("v05", Some("ph:1")).unwrap();
        assert!((qty1.total_gross_floor_area_m2 - 60.0).abs() < 1e-6);
        assert!(qty1.mass_volume_by_usage.is_empty());
        assert!(qty1.rebar_mass_kg < 1e-6);

        let qty2 = engine.compute_quantities("v05", Some("ph:2")).unwrap();
        assert!((qty2.mass_volume_by_usage[&MassUsage::Residential] - 7.0).abs() < 1e-6);
        let expected_rebar_kg = 10.0 * 2.0 * std::f64::consts::PI * 0.01 * 0.01 * 7850.0;
        assert!((qty2.rebar_mass_kg - expected_rebar_kg).abs() < 1e-4);

        // ModelLinks
        let links = engine.list_model_links("v05").unwrap();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].id, "link:mep");

        // dependent_entity_ids on wall:1 includes grp:1 and cov:1
        let snap = engine.get_snapshot("v05").unwrap();
        assert_eq!(
            coordination_report(&snap, Some("ph:1"))
                .unwrap()
                .structural_ids,
            ["slab:1"]
        );
        assert_eq!(
            coordination_report(&snap, Some("ph:2"))
                .unwrap()
                .structural_ids,
            ["rebar:1", "slab:1"]
        );
        let deps = dependent_entity_ids(&snap, ["wall:1"]);
        assert!(deps.contains("grp:1"));
        assert!(deps.contains("cov:1"));

        // v0.4.0 -> v0.5.0 migration via import_json_with_migration
        let v04 = json!({
            "format": "bimbo",
            "version": "0.4.0",
            "revision": 1,
            "roots": ["site:main"],
            "entities": {
                "site:main": {
                    "id": "site:main",
                    "type": "Site",
                    "name": "V04 Site",
                    "parent": null
                }
            }
        });
        let v04_str = serde_json::to_string(&v04).unwrap();
        engine
            .import_json_with_migration(Some("v04-migrated".into()), &v04_str, true)
            .unwrap();
        assert_eq!(
            engine.get_snapshot("v04-migrated").unwrap().version,
            bimbo_schema::BIMBO_VERSION
        );
    }
}
