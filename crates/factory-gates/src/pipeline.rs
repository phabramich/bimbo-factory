use std::collections::BTreeSet;

use bimbo_engine::norms::NormsReport;
use bimbo_schema::{validate_model, BimboModel, ModelIndex};
use serde_json::json;

use crate::ai_review::{
    run_ai_review, suggest_mep_clash_fix, suggest_standard_fix, AiReviewOutput,
};
use crate::clashes::{compute_delta_clashes_with_config, DeltaClashReport};
use crate::norms::evaluate_norms_gate;
use crate::standards::{evaluate_standards, StandardFinding};
use crate::tep::{compute_tep_diff, TepDiff};
use factory_vcs::{
    diff_models, resolve_storey_id, ActorType, GateResult, GateStatus, NewBotThread, ReviewAnchor,
    ReviewSeverity, ReviewSource, SemanticDiff, StandardsConfig, VcsError,
};

#[derive(Clone, Debug)]
pub struct PipelineOutput {
    pub overall_status: GateStatus,
    pub gates: Vec<GateResult>,
    pub diff: SemanticDiff,
    pub tep_diff: TepDiff,
    pub delta_clashes: DeltaClashReport,
    pub standards_findings: Vec<StandardFinding>,
    pub norms_report: NormsReport,
    pub ai_review: AiReviewOutput,
    pub bot_threads: Vec<NewBotThread>,
}

pub fn run_mr_pipeline(
    base: &BimboModel,
    head: &BimboModel,
    base_commit: Option<String>,
    head_commit: String,
    standards: &StandardsConfig,
) -> Result<PipelineOutput, VcsError> {
    let head_index = ModelIndex::build(head);
    let diff = diff_models(base, head, base_commit, head_commit)?;
    let tep_diff = compute_tep_diff(base, head);
    let delta_clashes = compute_delta_clashes_with_config(base, head, standards);
    let schema_res = validate_model(head);
    let standards_findings = evaluate_standards(head, &diff, standards);
    let ai_review = run_ai_review(
        base,
        head,
        &diff,
        &tep_diff,
        &delta_clashes,
        &standards_findings,
        standards,
    );

    let mut bot_threads = Vec::new();

    // Gate 1: Schema compiler
    let schema_gate = match &schema_res {
        Ok(()) => GateResult {
            id: "schema".to_owned(),
            name: "BIMbo Schema Compiler".to_owned(),
            status: GateStatus::Pass,
            blocking: true,
            summary: format!("Схема валидна ({} сущностей)", head.entities.len()),
            details: json!({ "errorCount": 0, "errors": [] }),
        },
        Err(errors) => {
            for (i, err) in errors.iter().take(10).enumerate() {
                let ids = err
                    .entity_id
                    .as_ref()
                    .map(|id| vec![id.clone()])
                    .unwrap_or_default();
                let pt = err.entity_id.as_deref().and_then(|id| {
                    head_index.world_aabb(id).map(|b| {
                        [
                            0.5 * (b.min[0] + b.max[0]),
                            0.5 * (b.min[1] + b.max[1]),
                            0.5 * (b.min[2] + b.max[2]),
                        ]
                    })
                });
                let storey_id = err
                    .entity_id
                    .as_deref()
                    .and_then(|id| resolve_storey_id(&head_index, id));
                bot_threads.push(NewBotThread {
                    bot_key: format!(
                        "ciStandard:SCHEMA_{:?}:{i}:{}",
                        err.code,
                        err.entity_id.as_deref().unwrap_or("doc")
                    ),
                    source: ReviewSource::CiStandard,
                    severity: ReviewSeverity::Blocker,
                    title: format!("Ошибка схемы: {:?}", err.code),
                    rule_code: Some(format!("SCHEMA_{:?}", err.code)),
                    anchor: ReviewAnchor {
                        entity_ids: ids,
                        point: pt,
                        storey_id,
                    },
                    body: err.message.clone(),
                    author: "bimbo-compiler".to_owned(),
                    actor_type: ActorType::Pipeline,
                    suggested_intent: None,
                    suggested_fix_label: None,
                });
            }
            GateResult {
                id: "schema".to_owned(),
                name: "BIMbo Schema Compiler".to_owned(),
                status: GateStatus::Fail,
                blocking: true,
                summary: format!("Ошибки валидации модели: {}", errors.len()),
                details: json!({
                    "errorCount": errors.len(),
                    "errors": errors,
                }),
            }
        }
    };

    // Gate 2: Delta 3D BVH Clashes (including worsened clashes)
    let new_clash_count = delta_clashes.new_clashes.len();
    let worsened_clash_count = delta_clashes.worsened_clashes.len();
    let clash_status = if new_clash_count > standards.max_new_clashes || worsened_clash_count > 0 {
        GateStatus::Fail
    } else {
        GateStatus::Pass
    };
    let clash_gate = GateResult {
        id: "clashes".to_owned(),
        name: "3D BVH Delta Clashes".to_owned(),
        status: clash_status,
        blocking: true,
        summary: if new_clash_count == 0 && worsened_clash_count == 0 {
            format!(
                "Новых коллизий: 0 (исправлено: {}, фоновых: {})",
                delta_clashes.resolved_clashes.len(),
                delta_clashes.existing_clashes.len()
            )
        } else {
            format!(
                "Новых: {new_clash_count}, ухудшившихся: {worsened_clash_count} (допустимо ≤ {})",
                standards.max_new_clashes
            )
        },
        details: serde_json::to_value(&delta_clashes)?,
    };

    for clash in &delta_clashes.new_clashes {
        let mut pair = [clash.entity_a.clone(), clash.entity_b.clone()];
        pair.sort();
        let storey_id = resolve_storey_id(&head_index, &clash.entity_a)
            .or_else(|| resolve_storey_id(&head_index, &clash.entity_b));
        let fix = suggest_mep_clash_fix(head, clash);
        let (suggested_intent, suggested_fix_label) = match fix {
            Some((intent, label)) => (Some(intent), Some(label)),
            None => (None, None),
        };
        let a_name = head
            .entities
            .get(&clash.entity_a)
            .map(|e| e.name().to_owned())
            .unwrap_or_else(|| clash.entity_a.clone());
        let b_name = head
            .entities
            .get(&clash.entity_b)
            .map(|e| e.name().to_owned())
            .unwrap_or_else(|| clash.entity_b.clone());

        bot_threads.push(NewBotThread {
            bot_key: format!("ciClash:{:?}:{}:{}", clash.kind, pair[0], pair[1]),
            source: ReviewSource::CiClash,
            severity: ReviewSeverity::Blocker,
            title: format!("3D коллизия: «{a_name}» × «{b_name}»"),
            rule_code: Some(format!("CLASH_{:?}", clash.kind)),
            anchor: ReviewAnchor {
                entity_ids: vec![clash.entity_a.clone(), clash.entity_b.clone()],
                point: Some(clash.point),
                storey_id,
            },
            body: format!(
                "Пересечение {:?} в точке [{:.2}, {:.2}, {:.2}] м (глубина проникновения {:.3} м).",
                clash.kind, clash.point[0], clash.point[1], clash.point[2], clash.penetration_m
            ),
            author: "clash-ci-bot".to_owned(),
            actor_type: ActorType::Pipeline,
            suggested_intent,
            suggested_fix_label,
        });
    }

    // Gate 3: Corporate Standards-as-Code
    let blocking_std_count = standards_findings.iter().filter(|f| f.blocking).count();
    let warn_std_count = standards_findings.iter().filter(|f| !f.blocking).count();
    let std_status = if blocking_std_count > 0 {
        GateStatus::Fail
    } else if warn_std_count > 0 {
        GateStatus::Warn
    } else {
        GateStatus::Pass
    };
    let standards_gate = GateResult {
        id: "standards".to_owned(),
        name: "Корпоративные стандарты".to_owned(),
        status: std_status,
        blocking: true,
        summary: if blocking_std_count == 0 && warn_std_count == 0 {
            "Все нормы компании соблюдены".to_owned()
        } else {
            format!("Блокеров: {blocking_std_count}, предупреждений: {warn_std_count}")
        },
        details: json!({
            "blockingCount": blocking_std_count,
            "warningCount": warn_std_count,
            "findings": standards_findings,
        }),
    };

    for finding in &standards_findings {
        let fix = suggest_standard_fix(head, finding, standards);
        let (suggested_intent, suggested_fix_label) = match fix {
            Some((intent, label)) => (Some(intent), Some(label)),
            None => (None, None),
        };
        let key_ids = finding.entity_ids.join(",");
        bot_threads.push(NewBotThread {
            bot_key: format!("ciStandard:{}:{key_ids}", finding.rule_code),
            source: ReviewSource::CiStandard,
            severity: finding.severity,
            title: finding.title.clone(),
            rule_code: Some(finding.rule_code.clone()),
            anchor: ReviewAnchor {
                entity_ids: finding.entity_ids.clone(),
                point: finding.point,
                storey_id: finding.storey_id.clone(),
            },
            body: finding.message.clone(),
            author: "standards-ci-bot".to_owned(),
            actor_type: ActorType::Pipeline,
            suggested_intent,
            suggested_fix_label,
        });
    }

    // Gate 4: AI Design & TEP Reviewer (advisory unless blocking issues elsewhere)
    let ai_has_warnings = ai_review.notes.iter().any(|n| {
        matches!(
            n.severity,
            ReviewSeverity::Warning | ReviewSeverity::Blocker
        )
    });
    let ai_status = if ai_has_warnings || blocking_std_count > 0 || new_clash_count > 0 {
        GateStatus::Warn
    } else {
        GateStatus::Pass
    };
    let ai_gate = GateResult {
        id: "ai_review".to_owned(),
        name: "AI-ревью и ТЭП".to_owned(),
        status: ai_status,
        blocking: false,
        summary: ai_review.summary.clone(),
        details: json!({
            "mode": ai_review.mode,
            "notes": ai_review.notes,
        }),
    };

    bot_threads.extend(ai_review.threads.clone());

    // Gate 5: Russian Developer Engineering Norms (Insolation, KEO, Fire Egress, Parking)
    let std_rule_keys: BTreeSet<String> = standards_findings
        .iter()
        .flat_map(|f| {
            f.entity_ids
                .iter()
                .map(|id| format!("{}:{id}", f.rule_code))
        })
        .collect();
    let norms_out = evaluate_norms_gate(base, head, standards, &std_rule_keys);
    bot_threads.extend(norms_out.bot_threads);

    let gates = vec![
        schema_gate,
        clash_gate,
        standards_gate,
        ai_gate,
        norms_out.gate,
    ];
    let overall_status = if gates
        .iter()
        .any(|g| g.blocking && g.status == GateStatus::Fail)
    {
        GateStatus::Fail
    } else if gates.iter().any(|g| g.status != GateStatus::Pass) {
        GateStatus::Warn
    } else {
        GateStatus::Pass
    };

    Ok(PipelineOutput {
        overall_status,
        gates,
        diff,
        tep_diff,
        delta_clashes,
        standards_findings,
        norms_report: norms_out.report,
        ai_review,
        bot_threads,
    })
}
