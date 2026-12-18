//! Layer 1: Content-addressed BIM model VCS (commits, branches, semantic diff, 3-way merge, MRs).

pub mod diff;
pub mod error;
pub mod library;
pub mod merge;
pub mod model;
pub mod store;

pub use diff::{
    canonical_entity_hash, canonical_tree_hash, diff_models, model_diff_to_patch,
    resolve_storey_id, DiffAddedItem, DiffDeletedItem, DiffModifiedItem, DiffSummaryCounts,
    FieldChange, SemanticDiff,
};
pub use error::VcsError;
pub use library::{default_family_records, evaluate_family};
pub use merge::{find_lca, three_way_merge};
pub use model::{
    ActorType, ArtifactKind, AssetBlobRecord, AssetRecord, BranchRecord, BuildArtifactRecord,
    CommitRecord, ConflictChoice, ConflictKind, DirtyStatus, EvaluatedFamily, FamilyKind,
    FamilyParamDef, FamilyParamType, FamilyRecord, GateResult, GateRunRecord, GateStatus,
    LibraryMaterialSpec, MergeConflict, MergeOutcome, MergeRequestRecord, MergeRequestStatus,
    NewBotThread, NormsGateConfig, OpeningTaskRecord, OpeningTaskStatus, RepoPipelineRun,
    RepoRecord, RepoSummary, ReviewAnchor, ReviewComment, ReviewSeverity, ReviewSource,
    ReviewThreadRecord, RuleWaiver, StandardsConfig, ThreadStatus,
};
pub use store::{validate_branch_name, validate_slug, workspace_doc_id, VcsStore};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use bimbo_schema::{
        AssemblyTypeEntity, AssemblyUsage, BimboModel, BuildingEntity, BuildingKind, Entity,
        EntityMeta, LayerRole, MaterialCategory, MaterialEntity, MaterialLayer, Placement2,
        StoreyEntity, StoreyKind, VerticalSpan, WallAlignment, WallEntity,
    };

    use super::*;

    fn base_model() -> BimboModel {
        let mut model = BimboModel::empty_site("site:main", "Main Site");
        let entities = vec![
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
                id: "asm:w200".into(),
                name: "Wall 200".into(),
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
                name: "Building 1".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "storey:1".into(),
                name: "Level 1".into(),
                parent: Some("bldg:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            Entity::Wall(WallEntity {
                id: "wall:a".into(),
                name: "Wall A".into(),
                parent: Some("storey:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w200".into(),
                curve: bimbo_schema::Curve2::Line {
                    start: [0.0, 0.0],
                    end: [6.0, 0.0],
                },
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: Default::default(),
                slant_rad: 0.0,
            }),
        ];
        for e in entities {
            model.entities.insert(e.id().to_owned(), Arc::new(e));
        }
        model
    }

    fn make_wall(id: &str, name: &str, start: [f64; 2], end: [f64; 2]) -> Entity {
        Entity::Wall(WallEntity {
            id: id.into(),
            name: name.into(),
            parent: Some("storey:1".into()),
            meta: EntityMeta::default(),
            type_id: "asm:w200".into(),
            curve: bimbo_schema::Curve2::Line { start, end },
            base_offset: 0.0,
            span: VerticalSpan::Fixed { height: 3.0 },
            alignment: WallAlignment::Center,
            structural: true,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
        })
    }

    #[test]
    fn blob_dedup_commit_dag_and_diff() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let m0 = base_model();
        let (repo, branch, c0) = store
            .create_repo(
                "demo",
                "Demo",
                "Test repo",
                &m0,
                "alice",
                ActorType::Human,
                Some("init"),
            )
            .unwrap();
        assert!(branch.protected);
        assert_eq!(branch.workspace_doc_id, "ws:demo:main");

        let mut m1 = m0.clone();
        m1.entities.insert(
            "wall:b".into(),
            Arc::new(make_wall("wall:b", "Wall B", [6.0, 0.0], [6.0, 4.0])),
        );
        let c1 = store
            .commit_model(
                &repo.id,
                vec![c0.hash.clone()],
                &m1,
                "agent-1",
                ActorType::AiAgent,
                "add wall b",
                None,
            )
            .unwrap();

        let loaded = store.load_model(&repo.id, &c1.hash).unwrap();
        assert_eq!(loaded.entities.len(), m1.entities.len());

        let diff = diff_models(&m0, &m1, Some(c0.hash.clone()), c1.hash.clone()).unwrap();
        assert_eq!(diff.summary.added, 1);
        assert_eq!(diff.summary.modified, 0);
        assert_eq!(diff.summary.deleted, 0);
        assert_eq!(diff.added[0].id, "wall:b");
        assert_eq!(diff.added[0].storey_id.as_deref(), Some("storey:1"));
        assert!(diff.added[0].aabb.is_some());
    }

    #[test]
    fn older_shortcut_is_not_a_merge_base_and_stale_writes_roll_back() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let model = base_model();
        let (repo, _, start) = store
            .create_repo("dag", "Dag", "", &model, "gip", ActorType::Human, None)
            .unwrap();
        let mut push = |label: &str, parents| {
            store
                .commit_model(
                    &repo.id,
                    parents,
                    &model,
                    "gip",
                    ActorType::Human,
                    label,
                    None,
                )
                .unwrap()
                .hash
        };
        let common = push("new layout", vec![start.hash.clone()]);
        let a = push("a", vec![common.clone()]);
        let b = push("b", vec![a]);
        let c = push("c", vec![common.clone()]);
        let d = push("d", vec![c]);
        let left = push("AR", vec![b, start.hash.clone()]);
        let right = push("MEP", vec![d, start.hash]);
        assert_eq!(
            find_lca(&store, &repo.id, &left, &right).unwrap(),
            Some(common)
        );

        let stale = store.create_branch(&repo, "ar", Some("main")).unwrap();
        store.update_branch_head(&repo.id, "ar", &left).unwrap();
        let before = store.count_commits_for_repo(&repo.id).unwrap();
        let result =
            store.commit_to_branch(&stale, None, &model, "gip", ActorType::Human, "stale", None);
        assert!(matches!(result, Err(VcsError::MergeBlocked(_))));
        assert_eq!(store.count_commits_for_repo(&repo.id).unwrap(), before);
        assert_eq!(store.get_branch(&repo.id, "ar").unwrap().head_commit, left);
    }

    #[test]
    fn lca_and_three_way_merge_clean_and_conflict() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let base = base_model();
        let (repo, _main_b, c0) = store
            .create_repo(
                "merge-test",
                "Merge Test",
                "",
                &base,
                "alice",
                ActorType::Human,
                None,
            )
            .unwrap();

        let _b1 = store
            .create_branch(&repo, "feat/wall-b", Some("main"))
            .unwrap();
        let _b2 = store
            .create_branch(&repo, "feat/wall-c", Some("main"))
            .unwrap();

        // Branch 1 adds wall:b
        let mut ours = base.clone();
        ours.entities.insert(
            "wall:b".into(),
            Arc::new(make_wall("wall:b", "Wall B", [6.0, 0.0], [6.0, 4.0])),
        );
        let c_ours = store
            .commit_model(
                &repo.id,
                vec![c0.hash.clone()],
                &ours,
                "alice",
                ActorType::Human,
                "add b",
                None,
            )
            .unwrap();

        // Branch 2 adds wall:c
        let mut theirs = base.clone();
        theirs.entities.insert(
            "wall:c".into(),
            Arc::new(make_wall("wall:c", "Wall C", [0.0, 4.0], [6.0, 4.0])),
        );
        let c_theirs = store
            .commit_model(
                &repo.id,
                vec![c0.hash.clone()],
                &theirs,
                "bob",
                ActorType::Human,
                "add c",
                None,
            )
            .unwrap();

        let lca = find_lca(&store, &repo.id, &c_ours.hash, &c_theirs.hash)
            .unwrap()
            .unwrap();
        assert_eq!(lca, c0.hash);

        let clean = three_way_merge(&base, &ours, &theirs, &BTreeMap::new()).unwrap();
        match clean {
            MergeOutcome::Clean { model } => {
                assert!(model.entities.contains_key("wall:b"));
                assert!(model.entities.contains_key("wall:c"));
            }
            other => panic!("expected clean merge, got {other:?}"),
        }

        // Now modify wall:a differently in both branches -> conflict!
        let mut ours_conflict = ours.clone();
        ours_conflict.entities.insert(
            "wall:a".into(),
            Arc::new(make_wall("wall:a", "Wall A (Ours)", [0.0, 0.0], [7.0, 0.0])),
        );
        let mut theirs_conflict = theirs.clone();
        theirs_conflict.entities.insert(
            "wall:a".into(),
            Arc::new(make_wall(
                "wall:a",
                "Wall A (Theirs)",
                [0.0, 0.0],
                [8.0, 0.0],
            )),
        );

        let conflict_res =
            three_way_merge(&base, &ours_conflict, &theirs_conflict, &BTreeMap::new()).unwrap();
        match conflict_res {
            MergeOutcome::Conflicts { conflicts } => {
                assert_eq!(conflicts.len(), 1);
                assert_eq!(conflicts[0].entity_id, "wall:a");
                assert_eq!(conflicts[0].kind, ConflictKind::ModifyModify);
            }
            other => panic!("expected conflict, got {other:?}"),
        }

        let mut resolutions = BTreeMap::new();
        resolutions.insert("wall:a".to_owned(), ConflictChoice::TakeTheirs);
        let resolved =
            three_way_merge(&base, &ours_conflict, &theirs_conflict, &resolutions).unwrap();
        match resolved {
            MergeOutcome::Clean { model } => {
                assert_eq!(model.entities["wall:a"].name(), "Wall A (Theirs)");
            }
            other => panic!("expected resolved clean merge, got {other:?}"),
        }
    }

    #[test]
    fn bot_thread_sync_preserves_human_comments_and_auto_resolves() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let m0 = base_model();
        let (repo, _b, _c0) = store
            .create_repo(
                "threads",
                "Threads",
                "",
                &m0,
                "alice",
                ActorType::Human,
                None,
            )
            .unwrap();
        let _feat = store.create_branch(&repo, "feat/x", Some("main")).unwrap();
        let mr = store
            .create_mr(&repo.id, "Test MR", "", "feat/x", "main", "alice")
            .unwrap();

        let human = store
            .create_thread(
                &mr.id,
                ReviewSource::Human,
                ReviewSeverity::Info,
                "Human note",
                None,
                &ReviewAnchor::default(),
                "alice",
                ActorType::Human,
                "Check this wall",
                None,
                None,
            )
            .unwrap();

        store
            .sync_bot_threads(
                &mr.id,
                &[NewBotThread {
                    bot_key: "ciStandard:TEST:wall:a".into(),
                    source: ReviewSource::CiStandard,
                    severity: ReviewSeverity::Blocker,
                    title: "Rule X".into(),
                    rule_code: Some("TEST".into()),
                    anchor: ReviewAnchor {
                        entity_ids: vec!["wall:a".into()],
                        point: Some([3.0, 0.0, 1.5]),
                        storey_id: Some("storey:1".into()),
                    },
                    body: "Problem detected".into(),
                    author: "standards-bot".into(),
                    actor_type: ActorType::Pipeline,
                    suggested_intent: None,
                    suggested_fix_label: None,
                }],
            )
            .unwrap();

        let threads = store.list_threads(&mr.id).unwrap();
        assert_eq!(threads.len(), 2);

        // Re-sync with empty bot threads -> bot thread auto-resolved, human untouched.
        store.sync_bot_threads(&mr.id, &[]).unwrap();
        let threads_after = store.list_threads(&mr.id).unwrap();
        assert_eq!(threads_after.len(), 2);
        let h_after = threads_after.iter().find(|t| t.id == human.id).unwrap();
        assert_eq!(h_after.status, ThreadStatus::Open);
        let b_after = threads_after
            .iter()
            .find(|t| t.bot_key.as_deref() == Some("ciStandard:TEST:wall:a"))
            .unwrap();
        assert_eq!(b_after.status, ThreadStatus::Resolved);
    }

    #[test]
    fn duplicate_mr_guard_status_toggle_branch_delete_and_ai_resolved() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let m0 = base_model();
        let (repo, _b, _c0) = store
            .create_repo(
                "lifecycle",
                "Lifecycle",
                "",
                &m0,
                "alice",
                ActorType::Human,
                None,
            )
            .unwrap();
        store.create_branch(&repo, "feat/a", Some("main")).unwrap();
        let mr = store
            .create_mr(&repo.id, "First MR", "", "feat/a", "main", "alice")
            .unwrap();

        // Duplicate open MR is rejected.
        let dup = store.create_mr(&repo.id, "Dup MR", "", "feat/a", "main", "alice");
        assert!(matches!(dup, Err(VcsError::AlreadyExists(_))));

        // Deleting branch with an open MR is rejected; protected main is rejected.
        assert!(matches!(
            store.delete_branch(&repo.id, "main"),
            Err(VcsError::ProtectedBranch(_))
        ));
        assert!(matches!(
            store.delete_branch(&repo.id, "feat/a"),
            Err(VcsError::InvalidArgument(_))
        ));

        // AiReviewer resolved thread stays resolved on re-sync with identical body.
        let ai_spec = NewBotThread {
            bot_key: "aiReviewer:TEP_SUMMARY".into(),
            source: ReviewSource::AiReviewer,
            severity: ReviewSeverity::Suggestion,
            title: "TEP Summary".into(),
            rule_code: Some("AI_TEP_SUMMARY".into()),
            anchor: ReviewAnchor::default(),
            body: "All good".into(),
            author: "product-ai".into(),
            actor_type: ActorType::AiAgent,
            suggested_intent: None,
            suggested_fix_label: None,
        };
        store
            .sync_bot_threads(&mr.id, std::slice::from_ref(&ai_spec))
            .unwrap();
        let ai_thread = store
            .list_threads(&mr.id)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        store
            .set_thread_status(&mr.id, &ai_thread.id, ThreadStatus::Resolved)
            .unwrap();
        store.sync_bot_threads(&mr.id, &[ai_spec]).unwrap();
        let ai_after = store.get_thread(&mr.id, &ai_thread.id).unwrap();
        assert_eq!(ai_after.status, ThreadStatus::Resolved);

        // Close MR -> branch can be deleted; or reopen MR.
        let closed = store
            .set_mr_status(&repo.id, &mr.id, MergeRequestStatus::Closed)
            .unwrap();
        assert_eq!(closed.status, MergeRequestStatus::Closed);
        let replacement = store
            .create_mr(&repo.id, "Second MR", "", "feat/a", "main", "bob")
            .unwrap();
        assert!(matches!(
            store.set_mr_status(&repo.id, &mr.id, MergeRequestStatus::Open),
            Err(VcsError::AlreadyExists(_))
        ));
        store
            .set_mr_status(&repo.id, &replacement.id, MergeRequestStatus::Closed)
            .unwrap();
        let reopened = store
            .set_mr_status(&repo.id, &mr.id, MergeRequestStatus::Open)
            .unwrap();
        assert_eq!(reopened.status, MergeRequestStatus::Open);

        store
            .set_mr_status(&repo.id, &mr.id, MergeRequestStatus::Closed)
            .unwrap();
        let deleted_ws = store.delete_branch(&repo.id, "feat/a").unwrap();
        assert_eq!(deleted_ws, "ws:lifecycle:feat__a");
    }

    #[test]
    fn gate_run_history_for_mr_and_repo() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let m0 = base_model();
        let (repo, _b, c0) = store
            .create_repo(
                "pipelines",
                "Pipelines",
                "",
                &m0,
                "alice",
                ActorType::Human,
                None,
            )
            .unwrap();
        store
            .create_branch(&repo, "feat/pipe", Some("main"))
            .unwrap();
        let mr = store
            .create_mr(&repo.id, "Pipeline MR", "", "feat/pipe", "main", "alice")
            .unwrap();

        let empty_val = serde_json::json!({});
        let gates_fail = vec![GateResult {
            id: "schema".to_owned(),
            name: "Schema".to_owned(),
            status: GateStatus::Fail,
            blocking: true,
            summary: "fail".to_owned(),
            details: empty_val.clone(),
        }];
        let gates_pass = vec![GateResult {
            id: "schema".to_owned(),
            name: "Schema".to_owned(),
            status: GateStatus::Pass,
            blocking: true,
            summary: "pass".to_owned(),
            details: empty_val.clone(),
        }];

        let run1 = store
            .save_gate_run(
                &mr.id,
                &c0.hash,
                &c0.hash,
                GateStatus::Fail,
                &gates_fail,
                &empty_val,
                &empty_val,
            )
            .unwrap();
        let run2 = store
            .save_gate_run(
                &mr.id,
                &c0.hash,
                &c0.hash,
                GateStatus::Pass,
                &gates_pass,
                &empty_val,
                &empty_val,
            )
            .unwrap();

        let mr_runs = store.list_gate_runs_for_mr(&mr.id, 10).unwrap();
        assert_eq!(mr_runs.len(), 2);
        assert_eq!(mr_runs[0].id, run2.id);
        assert_eq!(mr_runs[0].overall_status, GateStatus::Pass);
        assert_eq!(mr_runs[1].id, run1.id);
        assert_eq!(mr_runs[1].overall_status, GateStatus::Fail);

        let repo_runs = store.list_gate_runs_for_repo(&repo.id, 10).unwrap();
        assert_eq!(repo_runs.len(), 2);
        assert_eq!(repo_runs[0].mr_number, mr.number);
        assert_eq!(repo_runs[0].mr_title, "Pipeline MR");
        assert_eq!(repo_runs[0].source_branch, "feat/pipe");
        assert_eq!(repo_runs[0].target_branch, "main");
        assert_eq!(repo_runs[0].run.id, run2.id);

        assert_eq!(store.count_gate_runs_for_repo(&repo.id).unwrap(), 2);
        assert_eq!(store.count_commits_for_repo(&repo.id).unwrap(), 1);
    }

    #[test]
    fn catalog_archive_is_immutable_and_survives_v2_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("vcs.db");
        let mut store = VcsStore::open(&db).unwrap();
        let original = store.create_family(&default_family_records()[1]).unwrap();
        drop(store);
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch("DROP TABLE family_history; PRAGMA user_version=2;")
            .unwrap();
        let mut store = VcsStore::open(&db).unwrap();
        let mut next = original.clone();
        next.name = "New kitchen".into();
        next.version = "2.1.0".into();
        let saved = store.publish_family(&next, &original.version).unwrap();
        assert_ne!(
            evaluate_family(&original, &BTreeMap::new())
                .unwrap()
                .type_id,
            evaluate_family(&saved, &BTreeMap::new()).unwrap().type_id
        );
        assert!(store.publish_family(&original, &next.version).is_err());
        assert!(store.publish_family(&next, &original.version).is_err());
        let mut invalid = next.clone();
        invalid.version = "2.2".into();
        invalid.name.clear();
        assert!(store.publish_family(&invalid, &next.version).is_err());
        drop(store);
        let store = VcsStore::open(&db).unwrap();
        assert_eq!(
            store
                .family_version(&original.slug, Some(&original.version))
                .unwrap(),
            original
        );
        assert_eq!(
            store.family_versions(&original.id).unwrap(),
            vec![saved, original]
        );
    }

    #[test]
    fn parametric_and_static_family_evaluation_and_validation() {
        let families = default_family_records();
        assert_eq!(families.len(), 2);

        let ahu = families
            .iter()
            .find(|f| f.id == "fam:hvac-ahu-compact")
            .unwrap();
        let ahu_eval = evaluate_family(ahu, &BTreeMap::new()).unwrap();
        assert!(ahu_eval.type_id.starts_with("famtype:hvac-ahu-compact_"));
        assert_eq!(
            evaluate_family(ahu, &BTreeMap::new()).unwrap().type_id,
            ahu_eval.type_id
        );
        assert_eq!(ahu_eval.connectors.len(), 2);
        assert!((ahu_eval.bbox.max[0] - ahu_eval.bbox.min[0] - 1.2).abs() < 1e-6);

        let kitchen = families
            .iter()
            .find(|f| f.id == "fam:param-kitchen-module")
            .unwrap();
        let k_default = evaluate_family(kitchen, &BTreeMap::new()).unwrap();
        assert!((k_default.bbox.max[0] - k_default.bbox.min[0] - 2.4).abs() < 1e-6);
        assert_eq!(k_default.connectors.len(), 2);

        let mut custom = BTreeMap::new();
        custom.insert("widthM".to_owned(), serde_json::json!(3.6));
        custom.insert("sections".to_owned(), serde_json::json!(6));
        custom.insert("includeUpperCabinets".to_owned(), serde_json::json!(false));
        let k_custom = evaluate_family(kitchen, &custom).unwrap();
        assert!((k_custom.bbox.max[0] - k_custom.bbox.min[0] - 3.6).abs() < 1e-6);
        assert_ne!(k_custom.type_id, k_default.type_id);
        custom.insert("widthM".into(), serde_json::json!(3.6012));
        let near = evaluate_family(kitchen, &custom).unwrap();
        assert_ne!(near.type_id, k_custom.type_id);
        assert_eq!(
            near,
            evaluate_family(kitchen, &near.resolved_params).unwrap()
        );
        assert!(k_custom.bbox.max[2] < 1.2);

        let mut bad_nan = BTreeMap::new();
        bad_nan.insert("widthM".to_owned(), serde_json::json!("not-a-number"));
        assert!(evaluate_family(kitchen, &bad_nan).is_err());

        let mut out_of_range = BTreeMap::new();
        out_of_range.insert("widthM".to_owned(), serde_json::json!(12.0));
        assert!(evaluate_family(kitchen, &out_of_range).is_err());
    }

    #[test]
    fn artifacts_assets_and_family_store_roundtrip() {
        let mut store = VcsStore::open_in_memory().unwrap();
        let m0 = base_model();
        let (repo, _b, c0) = store
            .create_repo(
                "artifacts-repo",
                "Artifacts",
                "",
                &m0,
                "alice",
                ActorType::Human,
                None,
            )
            .unwrap();

        // A failure on the second file must roll back the entire package.
        let files = ["a", "b"].map(|label| {
            crate::store::BuildFile::new(
                ArtifactKind::RoomsCsv,
                label,
                "rooms.csv",
                "text/csv",
                label.as_bytes().to_vec(),
            )
        });
        assert!(store
            .save_build_artifacts(&repo.id, &c0.hash, Some("main"), None, None, &files, "ci")
            .is_err());
        assert_eq!(store.count_build_artifacts_for_repo(&repo.id).unwrap(), 0);

        let a1 = store
            .save_build_artifact(
                &repo.id,
                &c0.hash,
                Some("main"),
                None,
                None,
                ArtifactKind::Ifc43,
                "IFC 4.3",
                "demo.ifc",
                "application/x-step",
                b"ISO-10303-21;END-ISO-10303-21;",
                "ci",
            )
            .unwrap();
        let a2 = store
            .save_build_artifact(
                &repo.id,
                &c0.hash,
                Some("feat/x"),
                Some(1),
                Some("gate:1"),
                ArtifactKind::Glb,
                "GLB",
                "demo.glb",
                "model/gltf-binary",
                b"glTF\x02\x00\x00\x00",
                "ci",
            )
            .unwrap();

        assert_eq!(store.count_build_artifacts_for_repo(&repo.id).unwrap(), 2);
        assert_eq!(
            store
                .list_build_artifacts(&repo.id, Some(ArtifactKind::Ifc43), None, None, 20)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .list_build_artifacts(&repo.id, None, Some(1), Some("gate:1"), 20)
                .unwrap()
                .len(),
            1
        );
        let (meta, bytes) = store.get_build_artifact_download(&repo.id, &a1.id).unwrap();
        assert_eq!(meta.filename, "demo.ifc");
        assert!(bytes.starts_with(b"ISO-10303-21"));
        let _ = a2;

        let asset = store
            .put_factory_asset(
                "test.glb",
                "Sample GLB",
                "glb",
                "model/gltf-binary",
                &["mep".to_owned()],
                b"glTF\x02\x00\x00\x00",
                "alice",
            )
            .unwrap();
        assert_eq!(store.list_factory_assets().unwrap().len(), 1);
        assert!(store.get_factory_asset(&asset.sha256).unwrap().is_some());

        for mut fam in default_family_records() {
            if fam.id == "fam:hvac-ahu-compact" {
                fam.asset_sha256 = Some(asset.sha256.clone());
            }
            store.create_family(&fam).unwrap();
        }
        assert_eq!(store.count_families().unwrap(), 2);
        let loaded = store.get_family("param-kitchen-module").unwrap();
        assert_eq!(loaded.kind, FamilyKind::Parametric);
    }

    #[test]
    fn three_way_merge_updates_bound_space_and_parametric_template_evaluates() {
        use bimbo_schema::{
            BuildingEntity, BuildingKind, Curve2, Entity, EntityMeta, JoinPolicy, MaterialCategory,
            MaterialEntity, Placement2, Polygon2, SpaceEntity, SpaceFunction, StoreyEntity,
            StoreyKind, VerticalSpan, WallAlignment, WallEntity,
        };
        use serde_json::json;

        let mut base = BimboModel::empty_site("site:m", "Site");
        for e in [
            Entity::Material(MaterialEntity {
                id: "mat:c".into(),
                name: "Conc".into(),
                parent: Some("site:m".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#CCCCCC".into(),
                opacity: 1.0,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:w".into(),
                name: "W".into(),
                parent: Some("site:m".into()),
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
                id: "b:1".into(),
                name: "B".into(),
                parent: Some("site:m".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "st:1".into(),
                name: "L1".into(),
                parent: Some("b:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            Entity::Wall(WallEntity {
                id: "w:s".into(),
                name: "S".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [5.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Wall(WallEntity {
                id: "w:e".into(),
                name: "E".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([5.0, 0.0], [5.0, 4.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Wall(WallEntity {
                id: "w:n".into(),
                name: "N".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([5.0, 4.0], [0.0, 4.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Wall(WallEntity {
                id: "w:w".into(),
                name: "W".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 4.0], [0.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Space(SpaceEntity {
                id: "sp:1".into(),
                name: "Room".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                number: Some("101".into()),
                function: SpaceFunction::Living,
                geometry: bimbo_schema::Region2::Polygon(Polygon2 {
                    outer: vec![[0.1, 0.1], [4.9, 0.1], [4.9, 3.9], [0.1, 3.9]],
                    holes: Vec::new(),
                }),
                base_offset: 0.0,
                height: 3.0,
                unheated: false,
                boundary_walls: vec![],
            }),
        ] {
            base.entities.insert(e.id().to_owned(), Arc::new(e));
        }
        let sp = match base.entities.get("sp:1").unwrap().as_ref() {
            Entity::Space(s) => s.clone(),
            _ => panic!("expected Entity::Space"),
        };
        let mut bound_sp = sp;
        bound_sp.boundary_walls = bimbo_schema::boundary::bind(&base, &bound_sp).unwrap();
        base.entities
            .insert("sp:1".into(), Arc::new(Entity::Space(bound_sp)));

        // Both independently valid commits update the same derived space.
        let shift = |id: &str, y: f64| {
            let mut model = base.clone();
            let Entity::Wall(w) = Arc::make_mut(model.entities.get_mut(id).unwrap()) else {
                panic!()
            };
            let Curve2::Line { start, end } = &mut w.curve else {
                panic!()
            };
            start[1] = y;
            end[1] = y;
            let Entity::Space(sp) = model.entities["sp:1"].as_ref() else {
                panic!()
            };
            let geometry = bimbo_schema::boundary::resolve(&model, sp).unwrap();
            let Entity::Space(sp) = Arc::make_mut(model.entities.get_mut("sp:1").unwrap()) else {
                panic!()
            };
            sp.geometry = geometry;
            bimbo_schema::validate_model(&model).unwrap();
            model
        };
        let mut a = shift("w:n", 3.5);
        let mut b = shift("w:s", 0.5);
        let MergeOutcome::Clean { model } =
            three_way_merge(&base, &a, &b, &BTreeMap::new()).unwrap()
        else {
            panic!()
        };
        let Entity::Space(sp) = model.entities["sp:1"].as_ref() else {
            panic!()
        };
        assert!((sp.geometry.area() - 4.8 * 2.8).abs() < 1e-6);
        for (model, name) in [(&mut a, "A"), (&mut b, "B")] {
            let Entity::Space(sp) = Arc::make_mut(model.entities.get_mut("sp:1").unwrap()) else {
                panic!()
            };
            sp.name = name.into();
        }
        assert!(matches!(
            three_way_merge(&base, &a, &b, &BTreeMap::new()).unwrap(),
            MergeOutcome::Conflicts { .. }
        ));

        // Ours moves north wall up to y=5; theirs leaves walls untouched and adds another space or renames Room
        let mut ours = base.clone();
        if let Entity::Wall(mut wn) = ours.entities.get("w:n").unwrap().as_ref().clone() {
            wn.curve = Curve2::line([5.0, 5.0], [0.0, 5.0]);
            ours.entities
                .insert("w:n".into(), Arc::new(Entity::Wall(wn)));
        }
        let mut theirs = base.clone();
        if let Entity::Wall(mut we) = theirs.entities.get("w:e").unwrap().as_ref().clone() {
            we.curve = Curve2::line([5.0, 0.0], [5.0, 5.0]);
            theirs
                .entities
                .insert("w:e".into(), Arc::new(Entity::Wall(we)));
        }
        if let Entity::Wall(mut ww) = theirs.entities.get("w:w").unwrap().as_ref().clone() {
            ww.curve = Curve2::line([0.0, 5.0], [0.0, 0.0]);
            theirs
                .entities
                .insert("w:w".into(), Arc::new(Entity::Wall(ww)));
        }
        let outcome = three_way_merge(&base, &ours, &theirs, &BTreeMap::new()).unwrap();
        let MergeOutcome::Clean { model: merged } = outcome else {
            panic!("expected clean merge, got: {outcome:?}");
        };
        let merged_sp = match merged.entities.get("sp:1").unwrap().as_ref() {
            Entity::Space(s) => s,
            _ => panic!("expected Entity::Space"),
        };
        // Width 4.8 * height 4.8 = 23.04 m² after re-resolving bound walls!
        assert!(
            (merged_sp.geometry.area() - 23.04).abs() < 1e-4,
            "area={}",
            merged_sp.geometry.area()
        );

        // Parametric template evaluation test
        let fam = FamilyRecord {
            id: "fam:box-gen".into(),
            slug: "box-gen".into(),
            name: "Параметрический шкаф".into(),
            description: "Тест".into(),
            category: bimbo_schema::ComponentCategory::Casework,
            hosting: bimbo_schema::HostingMode::Floor,
            kind: FamilyKind::Parametric,
            version: "1.0.0".into(),
            ifc_class_hint: None,
            tags: vec![],
            asset_sha256: None,
            params_schema: vec![
                FamilyParamDef {
                    key: "w".into(),
                    label: "Ширина".into(),
                    param_type: FamilyParamType::Number,
                    unit: Some("м".into()),
                    min: Some(0.5),
                    max: Some(3.0),
                    step: Some(0.1),
                    default_value: json!(1.2),
                    description: "".into(),
                },
                FamilyParamDef {
                    key: "plinth".into(),
                    label: "Цоколь".into(),
                    param_type: FamilyParamType::Boolean,
                    unit: None,
                    min: None,
                    max: None,
                    step: None,
                    default_value: json!(true),
                    description: "".into(),
                },
            ],
            definition: json!({
                "generator": "parametric_template_v1",
                "template": {
                    "boxes": [
                        {
                            "min": [{"linear": {"param": "w", "scale": -0.5}}, 0.0, 0.1],
                            "max": [{"linear": {"param": "w", "scale": 0.5}}, 0.6, 2.0]
                        },
                        {
                            "when": "plinth",
                            "min": [{"linear": {"param": "w", "scale": -0.5}}, 0.05, 0.0],
                            "max": [{"linear": {"param": "w", "scale": 0.5}}, 0.55, 0.1]
                        }
                    ]
                }
            }),
            created_by: "test".into(),
            created_at_ms: 0,
            updated_at_ms: 0,
        };
        let mut p = BTreeMap::new();
        p.insert("w".into(), json!(2.0));
        let eval = evaluate_family(&fam, &p).unwrap();
        assert!((eval.bbox.max[0] - eval.bbox.min[0] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn load_model_arc_batches_over_500_caches_and_evicts_lru() {
        fn assert_send<T: Send>() {}
        assert_send::<VcsStore>();

        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("vcs.db");
        let mut store = VcsStore::open(&db).unwrap();

        let mut big = base_model();
        for i in 0..610usize {
            let id = format!("wall:extra-{i:03}");
            let y = (i as f64) * 0.5 + 1.0;
            big.entities.insert(
                id.clone(),
                Arc::new(make_wall(&id, &format!("Wall {i}"), [0.0, y], [4.0, y])),
            );
        }
        let expected_count = big.entities.len();
        assert!(expected_count > 600);

        let (repo, _, c0) = store
            .create_repo("big", "Big", "", &big, "alice", ActorType::Human, None)
            .unwrap();

        let first = store.load_model_arc(&repo.id, &c0.hash).unwrap();
        assert_eq!(first.entities.len(), expected_count);
        assert_eq!(first.entities, big.entities);

        let second = store.load_model_arc(&repo.id, &c0.hash).unwrap();
        assert!(Arc::ptr_eq(&first, &second));

        let owned = store.load_model(&repo.id, &c0.hash).unwrap();
        assert_eq!(owned.entities, big.entities);

        store.clear_model_cache();
        let reloaded = store.load_model_arc(&repo.id, &c0.hash).unwrap();
        assert!(!Arc::ptr_eq(&first, &reloaded));
        assert_eq!(reloaded.entities, big.entities);

        // Verify LRU eviction with capacity 16 using 17 distinct commits.
        store.clear_model_cache();
        let m_base = base_model();
        let mut commits = Vec::with_capacity(17);
        for i in 0..17usize {
            let mut m = m_base.clone();
            let wid = format!("wall:lru-{i:02}");
            let x = (i as f64) + 1.0;
            m.entities.insert(
                wid.clone(),
                Arc::new(make_wall(&wid, &format!("LRU {i}"), [x, 1.0], [x, 4.0])),
            );
            let parent = commits.last().cloned().unwrap_or_else(|| c0.hash.clone());
            let c = store
                .commit_model(
                    &repo.id,
                    vec![parent],
                    &m,
                    "alice",
                    ActorType::Human,
                    &format!("commit {i}"),
                    None,
                )
                .unwrap();
            commits.push(c.hash);
        }

        // Fill cache with commits 0..16; commit 0 is LRU, commit 15 is MRU.
        let mut loaded_arcs = Vec::with_capacity(16);
        for hash in &commits[..16] {
            loaded_arcs.push(store.load_model_arc(&repo.id, hash).unwrap());
        }
        // Touch commit 0 so it becomes MRU and commit 1 becomes LRU.
        let hit_0 = store.load_model_arc(&repo.id, &commits[0]).unwrap();
        assert!(Arc::ptr_eq(&loaded_arcs[0], &hit_0));

        // Loading commit 16 must evict commit 1, while keeping commit 0 cached.
        let _loaded_16 = store.load_model_arc(&repo.id, &commits[16]).unwrap();
        let still_cached_0 = store.load_model_arc(&repo.id, &commits[0]).unwrap();
        assert!(Arc::ptr_eq(&loaded_arcs[0], &still_cached_0));

        let evicted_1 = store.load_model_arc(&repo.id, &commits[1]).unwrap();
        assert!(!Arc::ptr_eq(&loaded_arcs[1], &evicted_1));

        // Verify missing-blob error message is preserved when SQLite blob is absent.
        let c1_record = store.get_commit(&repo.id, &commits[1]).unwrap();
        let target_blob = c1_record.tree.get("wall:lru-01").unwrap().clone();
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute(
                "DELETE FROM entity_blob WHERE sha256 = ?1",
                rusqlite::params![target_blob],
            )
            .unwrap();
        store.clear_model_cache();
        let err = store.load_model_arc(&repo.id, &commits[1]).unwrap_err();
        assert!(
            matches!(
                err,
                VcsError::Storage(ref msg)
                    if msg == &format!("missing entity blob '{target_blob}' for 'wall:lru-01'")
            ),
            "unexpected error: {err:?}"
        );
    }

    #[test]
    fn diff_models_populates_parent_and_to_compact_strips_payloads() {
        use bimbo_schema::{OpeningEntity, OpeningKind, OpeningPlacement};

        let make_opening = |id: &str, name: &str, offset: f64, width: f64| -> Entity {
            Entity::Opening(OpeningEntity {
                id: id.into(),
                name: name.into(),
                parent: Some("wall:a".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: offset,
                    sill_height: 0.0,
                    width,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: false,
            })
        };

        let mut base = base_model();
        base.entities.insert(
            "op:mod".into(),
            Arc::new(make_opening("op:mod", "Door Mod", 1.0, 0.9)),
        );
        base.entities.insert(
            "op:del".into(),
            Arc::new(make_opening("op:del", "Door Del", 3.0, 0.9)),
        );
        bimbo_schema::validate_model(&base).unwrap();

        let mut head = base.clone();
        head.entities.remove("op:del");
        head.entities.insert(
            "op:mod".into(),
            Arc::new(make_opening("op:mod", "Door Mod Updated", 1.0, 1.0)),
        );
        head.entities.insert(
            "op:add".into(),
            Arc::new(make_opening("op:add", "Door Add", 4.5, 0.9)),
        );
        bimbo_schema::validate_model(&head).unwrap();

        let diff = diff_models(&base, &head, Some("c0".into()), "c1".into()).unwrap();
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.modified.len(), 1);
        assert_eq!(diff.deleted.len(), 1);
        assert!(!diff.unchanged_ids.is_empty());
        assert_eq!(diff.unchanged_count, diff.unchanged_ids.len());

        assert_eq!(diff.added[0].id, "op:add");
        assert_eq!(diff.added[0].parent.as_deref(), Some("wall:a"));
        assert!(diff.added[0].after.is_object());
        assert!(diff.added[0].aabb.is_some());

        assert_eq!(diff.modified[0].id, "op:mod");
        assert_eq!(diff.modified[0].parent.as_deref(), Some("wall:a"));
        assert!(diff.modified[0].before.is_object());
        assert!(diff.modified[0].after.is_object());
        assert!(!diff.modified[0].fields.is_empty());

        assert_eq!(diff.deleted[0].id, "op:del");
        assert_eq!(diff.deleted[0].parent.as_deref(), Some("wall:a"));
        assert!(diff.deleted[0].before.is_object());
        assert!(diff.deleted[0].aabb.is_some());

        let compact = diff.to_compact();
        assert_eq!(compact.summary, diff.summary);
        assert_eq!(compact.unchanged_count, diff.unchanged_count);
        assert!(compact.unchanged_ids.is_empty());

        assert_eq!(compact.added[0].parent.as_deref(), Some("wall:a"));
        assert_eq!(compact.added[0].aabb, diff.added[0].aabb);
        assert_eq!(compact.added[0].after, serde_json::Value::Null);

        assert_eq!(compact.modified[0].parent.as_deref(), Some("wall:a"));
        assert_eq!(compact.modified[0].aabb, diff.modified[0].aabb);
        assert_eq!(compact.modified[0].fields, diff.modified[0].fields);
        assert_eq!(compact.modified[0].before, serde_json::Value::Null);
        assert_eq!(compact.modified[0].after, serde_json::Value::Null);

        assert_eq!(compact.deleted[0].parent.as_deref(), Some("wall:a"));
        assert_eq!(compact.deleted[0].aabb, diff.deleted[0].aabb);
        assert_eq!(compact.deleted[0].before, serde_json::Value::Null);

        let serialized = serde_json::to_value(&compact).unwrap();
        let added_obj = serialized["added"][0].as_object().unwrap();
        assert!(!added_obj.contains_key("after"));
        assert_eq!(added_obj["parent"], serde_json::json!("wall:a"));

        let modified_obj = serialized["modified"][0].as_object().unwrap();
        assert!(!modified_obj.contains_key("before"));
        assert!(!modified_obj.contains_key("after"));
        assert!(modified_obj.contains_key("fields"));
        assert_eq!(modified_obj["parent"], serde_json::json!("wall:a"));

        let deleted_obj = serialized["deleted"][0].as_object().unwrap();
        assert!(!deleted_obj.contains_key("before"));
        assert_eq!(deleted_obj["parent"], serde_json::json!("wall:a"));

        assert_eq!(serialized["unchangedIds"], serde_json::json!([]));
        assert_eq!(
            serialized["unchangedCount"],
            serde_json::json!(diff.unchanged_count)
        );

        let roundtrip: SemanticDiff = serde_json::from_value(serialized).unwrap();
        assert_eq!(roundtrip, compact);
    }
}
