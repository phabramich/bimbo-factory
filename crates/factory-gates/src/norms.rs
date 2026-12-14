use std::collections::BTreeSet;

use bimbo_engine::norms::{evaluate_norms, NormFindingItem, NormStatus, NormsReport};
use bimbo_schema::BimboModel;
use factory_vcs::{
    ActorType, GateResult, GateStatus, NewBotThread, ReviewAnchor, ReviewSeverity, ReviewSource,
    StandardsConfig,
};
use serde_json::json;

use crate::standards::is_rule_waived;

#[derive(Clone, Debug)]
pub struct NormsGateOutcome {
    pub gate: GateResult,
    pub report: NormsReport,
    pub regressions: Vec<NormFindingItem>,
    pub resolved_count: usize,
    pub waived_count: usize,
    pub bot_threads: Vec<NewBotThread>,
}

fn finding_key(f: &NormFindingItem) -> String {
    let mut ids = f.entity_ids.clone();
    ids.sort();
    format!("{}:{}", f.rule_code, ids.join(","))
}

pub fn evaluate_norms_gate(
    base: &BimboModel,
    head: &BimboModel,
    standards: &StandardsConfig,
    existing_standard_rules: &BTreeSet<String>,
) -> NormsGateOutcome {
    let cfg = &standards.norms;
    if !cfg.enabled {
        let report = evaluate_norms(head, &cfg.config);
        return NormsGateOutcome {
            gate: GateResult {
                id: "norms".to_owned(),
                name: "Инженерные нормы (Инсоляция · КЕО · Пожарка · Паркинг)".to_owned(),
                status: GateStatus::Pass,
                blocking: false,
                summary: "Проверка инженерных норм отключена в настройках репозитория".to_owned(),
                details: json!({ "enabled": false }),
            },
            report,
            regressions: Vec::new(),
            resolved_count: 0,
            waived_count: 0,
            bot_threads: Vec::new(),
        };
    }

    let base_report = evaluate_norms(base, &cfg.config);
    let head_report = evaluate_norms(head, &cfg.config);

    let base_fail_keys: BTreeSet<String> = base_report
        .findings
        .iter()
        .filter(|f| f.severity == NormStatus::Fail)
        .map(finding_key)
        .collect();
    let head_fail_keys: BTreeSet<String> = head_report
        .findings
        .iter()
        .filter(|f| f.severity == NormStatus::Fail)
        .map(finding_key)
        .collect();

    let resolved_count = base_fail_keys.difference(&head_fail_keys).count();

    let mut regressions = Vec::new();
    let mut baseline_failures = Vec::new();
    let mut waived_count = 0usize;

    for f in &head_report.findings {
        if f.severity != NormStatus::Fail {
            continue;
        }
        if is_rule_waived(&f.rule_code, &f.entity_ids, standards) {
            waived_count += 1;
            continue;
        }
        let key = finding_key(f);
        if base_fail_keys.contains(&key) {
            baseline_failures.push(f.clone());
        } else {
            regressions.push(f.clone());
        }
    }

    let blocking_items: Vec<&NormFindingItem> = if cfg.block_on_baseline {
        regressions.iter().chain(baseline_failures.iter()).collect()
    } else {
        regressions.iter().collect()
    };

    let will_block =
        !blocking_items.is_empty() && (cfg.block_on_regressions || cfg.block_on_baseline);

    let mut bot_threads = Vec::new();
    if will_block {
        for f in &blocking_items {
            // Avoid duplicating narrow corridor blockers when Gate #3 already flagged it
            if f.rule_code == "FIRE_CORRIDOR_WIDTH"
                && f.entity_ids.iter().any(|id| {
                    existing_standard_rules.contains(&format!("CORRIDOR_TOO_NARROW:{id}"))
                })
            {
                continue;
            }
            let key = finding_key(f);
            bot_threads.push(NewBotThread {
                bot_key: format!("ciNorm:{key}"),
                source: ReviewSource::CiNorm,
                severity: ReviewSeverity::Blocker,
                title: f.title.clone(),
                rule_code: Some(f.rule_code.clone()),
                anchor: ReviewAnchor {
                    entity_ids: f.entity_ids.clone(),
                    point: f.point,
                    storey_id: f.storey_id.clone(),
                },
                body: format!(
                    "[{}] {}{}",
                    f.domain,
                    f.message,
                    match (f.measured, f.limit) {
                        (Some(m), Some(l)) => format!(" (замер: {m:.2}, норма: {l:.2})"),
                        _ => String::new(),
                    }
                ),
                author: "norms-ci-bot".to_owned(),
                actor_type: ActorType::Pipeline,
                suggested_intent: None,
                suggested_fix_label: None,
            });
        }
    }

    let warn_count = head_report
        .findings
        .iter()
        .filter(|f| {
            f.severity == NormStatus::Warn
                && !is_rule_waived(&f.rule_code, &f.entity_ids, standards)
        })
        .count();

    let status = if will_block {
        GateStatus::Fail
    } else if !regressions.is_empty() && !cfg.block_on_regressions && cfg.block_on_baseline {
        GateStatus::Warn
    } else {
        GateStatus::Pass
    };
    let _ = warn_count;

    let summary = if will_block {
        format!(
            "Новых нарушений норм: {} (фоновых: {}, исправлено: {}, исключений: {})",
            regressions.len(),
            baseline_failures.len(),
            resolved_count,
            waived_count
        )
    } else if !regressions.is_empty() || !baseline_failures.is_empty() {
        format!(
            "Рекомендации по нормам: новых {} / фоновых {} (исправлено: {})",
            regressions.len(),
            baseline_failures.len(),
            resolved_count
        )
    } else {
        format!(
            "Инженерные нормы соблюдены (исправлено: {}, исключений: {})",
            resolved_count, waived_count
        )
    };

    let gate = GateResult {
        id: "norms".to_owned(),
        name: "Инженерные нормы (Инсоляция · КЕО · Пожарка · Паркинг)".to_owned(),
        status,
        blocking: cfg.block_on_regressions || cfg.block_on_baseline,
        summary,
        details: json!({
            "report": head_report,
            "regressions": regressions,
            "baselineFailures": baseline_failures,
            "resolvedCount": resolved_count,
            "waivedCount": waived_count,
        }),
    };

    NormsGateOutcome {
        gate,
        report: head_report,
        regressions,
        resolved_count,
        waived_count,
        bot_threads,
    }
}
