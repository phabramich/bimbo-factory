//! Layer 2: BIM Design Factory CI gates (delta clashes, TEP diff, standards, AI reviewer).

pub mod ai_review;
pub mod clashes;
pub mod norms;
pub mod pipeline;
pub mod standards;
pub mod tep;

pub use ai_review::{
    dry_run_intent, run_ai_review, suggest_mep_clash_fix, suggest_standard_fix, AiReviewNote,
    AiReviewOutput,
};
pub use clashes::{
    clash_key, compute_delta_clashes, compute_delta_clashes_with_config, ClashPairKey,
    DeltaClashReport,
};
pub use norms::{evaluate_norms_gate, NormsGateOutcome};
pub use pipeline::{run_mr_pipeline, PipelineOutput};
pub use standards::{evaluate_standards, is_rule_waived, StandardFinding};
pub use tep::{compute_tep_diff, CountDelta, MetricDelta, TepDiff};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use bimbo_intents::{compile_intent, BatchItem, Intent, SequentialIdGenerator};
    use bimbo_schema::{
        apply_patch, validate_model, AssemblyUsage, BimboModel, BuildingKind, LayerRole,
        MaterialCategory, MaterialLayer, MepDomain, MepNodeKind, MepSegmentKind, Placement2,
        Polygon2, Profile2, ProfileUsage, Region2, SpaceFunction, StoreyKind, VerticalSpan,
    };
    use factory_vcs::{GateStatus, StandardsConfig};

    use super::*;

    fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: vec![],
        })
    }

    fn apply_batch(model: &BimboModel, items: Vec<BatchItem>) -> BimboModel {
        let mut gen = SequentialIdGenerator::new();
        let compiled =
            compile_intent(model, &Intent::Batch { items }, "test-batch", &mut gen).unwrap();
        let next = apply_patch(model, &compiled.patch).unwrap();
        assert_eq!(validate_model(&next), Ok(()));
        next
    }

    fn build_base_and_bad_head() -> (BimboModel, BimboModel) {
        let base = BimboModel::empty_site("site:main", "Test Site");
        let base = apply_batch(
            &base,
            vec![
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMaterial {
                        id: Some("mat:conc".into()),
                        name: "Concrete".into(),
                        category: MaterialCategory::Concrete,
                        color: "#B8BDC2".into(),
                        opacity: 1.0,
                        density_kg_m3: Some(2400.0),
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: Some("asm:wall".into()),
                        name: "Wall 200".into(),
                        usage: AssemblyUsage::Wall,
                        layers: vec![MaterialLayer {
                            material_id: "mat:conc".into(),
                            thickness: 0.2,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateAssemblyType {
                        id: Some("asm:slab".into()),
                        name: "Slab 250".into(),
                        usage: AssemblyUsage::Slab,
                        layers: vec![MaterialLayer {
                            material_id: "mat:conc".into(),
                            thickness: 0.25,
                            role: LayerRole::Structure,
                        }],
                        fire_rating: None,
                        acoustic_rw_db: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateProfileType {
                        id: Some("prof:col300".into()),
                        name: "Col 300x300".into(),
                        usage: ProfileUsage::Structural,
                        profile: Profile2::Rect {
                            width: 0.3,
                            height: 0.3,
                        },
                        material_id: "mat:conc".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateProfileType {
                        id: Some("prof:duct200".into()),
                        name: "Duct 200".into(),
                        usage: ProfileUsage::Duct,
                        profile: Profile2::Circle { radius: 0.1 },
                        material_id: "mat:conc".into(),
                        roughness_m: None,
                        insulation_material_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateBuilding {
                        id: Some("bldg:1".into()),
                        name: "Building 1".into(),
                        placement: Placement2::default(),
                        kind: BuildingKind::Residential,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateStorey {
                        id: Some("storey:1".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Level 1".into(),
                        elevation: 0.0,
                        height: 3.0,
                        kind: StoreyKind::Ground,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateSpace {
                        id: Some("space:1_living".into()),
                        storey_id: "storey:1".into(),
                        name: "Living 1".into(),
                        function: SpaceFunction::Living,
                        number: Some("101".into()),
                        geometry: rect_region(0.0, 0.0, 6.0, 4.0),
                        base_offset: 0.0,
                        height: Some(3.0),
                        unheated: false,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMepSystem {
                        id: Some("sys:hvac".into()),
                        parent_id: None,
                        name: "HVAC".into(),
                        domain: MepDomain::HvacSupply,
                        color: "#0EA5E9".into(),
                        source_instance_id: None,
                        specs: None,
                        meta: None,
                    }),
                },
            ],
        );

        let head = apply_batch(
            &base,
            vec![
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateStorey {
                        id: Some("storey:2".into()),
                        parent_id: None,
                        building_id: Some("bldg:1".into()),
                        section_id: None,
                        name: "Level 2".into(),
                        elevation: 3.0,
                        height: 2.5,
                        kind: StoreyKind::Typical,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateColumn {
                        id: Some("col:2_c1".into()),
                        storey_id: "storey:2".into(),
                        type_id: "prof:col300".into(),
                        name: "Column C1 L2".into(),
                        base: [3.0, 4.0],
                        top_delta: None,
                        rotation_z: 0.0,
                        base_offset: 0.0,
                        span: Some(VerticalSpan::Fixed { height: 2.5 }),
                        height: None,
                        structural: true,
                        room_bounding: true,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateSpace {
                        id: Some("space:2_corridor".into()),
                        storey_id: "storey:2".into(),
                        name: "Corridor L2".into(),
                        function: SpaceFunction::Corridor,
                        number: Some("201".into()),
                        geometry: rect_region(1.0, 1.0, 7.0, 2.0),
                        base_offset: 0.0,
                        height: Some(2.5),
                        unheated: false,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMepNode {
                        id: Some("mnode:s".into()),
                        system_id: "sys:hvac".into(),
                        name: "Duct Start".into(),
                        position: [1.5, 4.0, 4.2],
                        kind: MepNodeKind::Elbow,
                        storey_id: Some("storey:2".into()),
                        port_ref: None,
                        fitting_instance_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMepNode {
                        id: Some("mnode:e".into()),
                        system_id: "sys:hvac".into(),
                        name: "Duct End".into(),
                        position: [6.0, 4.0, 4.2],
                        kind: MepNodeKind::FreeEnd,
                        storey_id: Some("storey:2".into()),
                        port_ref: None,
                        fitting_instance_id: None,
                        meta: None,
                    }),
                },
                BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::CreateMepSegment {
                        id: Some("mseg:hit".into()),
                        system_id: "sys:hvac".into(),
                        name: Some("Branch Duct".into()),
                        kind: MepSegmentKind::Duct,
                        type_id: "prof:duct200".into(),
                        start_node_id: "mnode:s".into(),
                        end_node_id: "mnode:e".into(),
                        mid_point: None,
                        roll_rad: 0.0,
                        insulation_thickness: None,
                        hosted_in_carrier_id: None,
                        meta: None,
                    }),
                },
            ],
        );

        (base, head)
    }

    #[test]
    fn narrow_rotated_corridor_is_flagged_without_distorting_its_outline() {
        let (base, mut head) = build_base_and_bad_head();
        let bimbo_schema::Entity::Space(room) =
            Arc::make_mut(head.entities.get_mut("space:2_corridor").unwrap())
        else {
            panic!("missing room")
        };
        let d = std::f64::consts::FRAC_1_SQRT_2;
        room.geometry = Region2::polygon(
            vec![[1., 1.], [5., 5.], [5. - d, 5. + d], [1. - d, 1. + d]],
            vec![],
        );
        let cfg = StandardsConfig::default();
        let diff = factory_vcs::diff_models(&base, &head, None, "c1".into()).unwrap();
        let findings = evaluate_standards(&head, &diff, &cfg);
        let narrow = findings
            .iter()
            .find(|f| f.rule_code == "CORRIDOR_TOO_NARROW")
            .unwrap();
        assert!(narrow.message.contains("1.00"));
        assert!(suggest_standard_fix(&head, narrow, &cfg).is_none());
    }

    #[test]
    fn pipeline_detects_clashes_and_standards_and_autofix_clears_them() {
        let (base, mut head) = build_base_and_bad_head();
        let mut cfg = StandardsConfig::default();
        cfg.norms.block_on_regressions = false;

        let out = run_mr_pipeline(&base, &head, Some("c0".into()), "c1".into(), &cfg).unwrap();
        assert_eq!(out.overall_status, GateStatus::Fail);
        assert_eq!(out.delta_clashes.new_clashes.len(), 1);
        assert!(out
            .standards_findings
            .iter()
            .any(|f| f.rule_code == "STOREY_HEIGHT_TOO_LOW"));
        assert!(out
            .standards_findings
            .iter()
            .any(|f| f.rule_code == "CORRIDOR_TOO_NARROW"));

        // Apply all verified suggested_intents sequentially.
        let fix_intents: Vec<Intent> = out
            .bot_threads
            .iter()
            .filter_map(|t| t.suggested_intent.as_ref())
            .map(|v| serde_json::from_value::<Intent>(v.clone()).unwrap())
            .collect();
        assert!(
            fix_intents.len() >= 3,
            "expected at least 3 verified auto-fixes, got {}",
            fix_intents.len()
        );

        for intent in fix_intents {
            let mut gen = SequentialIdGenerator::new();
            let compiled = compile_intent(&head, &intent, "test-fix", &mut gen).unwrap();
            head = apply_patch(&head, &compiled.patch).unwrap();
            assert_eq!(validate_model(&head), Ok(()));
        }

        let out_after =
            run_mr_pipeline(&base, &head, Some("c0".into()), "c2".into(), &cfg).unwrap();
        assert_eq!(out_after.delta_clashes.new_clashes.len(), 0);
        assert_eq!(
            out_after
                .standards_findings
                .iter()
                .filter(|f| f.blocking)
                .count(),
            0
        );
        assert_ne!(out_after.overall_status, GateStatus::Fail);
        assert!(out_after.tep_diff.total_space_area_m2.delta > 0.0);
        let _ = Arc::new(head);
    }

    #[test]
    fn norms_gate_blocks_regressions_and_allows_waiver() {
        let (base, head) = build_base_and_bad_head();
        let head = apply_batch(
            &head,
            vec![BatchItem {
                as_ref: None,
                intent: Box::new(Intent::CreateSpace {
                    id: Some("space:2_living".into()),
                    storey_id: "storey:2".into(),
                    name: "Dark Living L2".into(),
                    function: SpaceFunction::Living,
                    number: Some("202".into()),
                    geometry: rect_region(1.0, 2.5, 6.0, 5.5),
                    base_offset: 0.0,
                    height: Some(2.5),
                    unheated: false,
                    meta: None,
                }),
            }],
        );
        let mut cfg = StandardsConfig::default();
        // Default: block_on_regressions = true, so windowless new Living room fails KEO_TOO_LOW
        let out = run_mr_pipeline(&base, &head, Some("c0".into()), "c1".into(), &cfg).unwrap();
        let norms_gate = out.gates.iter().find(|g| g.id == "norms").unwrap();
        assert_eq!(norms_gate.status, GateStatus::Fail);
        assert!(out
            .bot_threads
            .iter()
            .any(|t| t.source == factory_vcs::ReviewSource::CiNorm
                && t.rule_code.as_deref() == Some("NORM_KEO")));

        cfg.waivers.push(factory_vcs::RuleWaiver {
            id: "waiv:1".into(),
            rule_code: "NORM_KEO".into(),
            entity_id: Some("space:2_living".into()),
            reason: "Светотехнический компенсирующий проект согласован".into(),
            approved_by: "gip".into(),
            expires_at_ms: None,
            created_at_ms: 0,
        });
        cfg.waivers.push(factory_vcs::RuleWaiver {
            id: "waiv:2".into(),
            rule_code: "FIRE_CORRIDOR_WIDTH".into(),
            entity_id: Some("space:2_corridor".into()),
            reason: "Локальное сужение допустимо".into(),
            approved_by: "gip".into(),
            expires_at_ms: None,
            created_at_ms: 0,
        });
        let waived_out =
            run_mr_pipeline(&base, &head, Some("c0".into()), "c1".into(), &cfg).unwrap();
        let waived_norms = waived_out.gates.iter().find(|g| g.id == "norms").unwrap();
        assert_ne!(waived_norms.status, GateStatus::Fail);
    }
}
