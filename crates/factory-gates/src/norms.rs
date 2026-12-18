use std::collections::{BTreeMap, BTreeSet};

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

// Only failed observations are paired. Their distance from the limit
// grows in the adverse direction for both minimum and maximum rules.
fn deficit(f: &NormFindingItem) -> f64 {
    f.measured.zip(f.limit).map_or(0., |(m, l)| (m - l).abs())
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
                name: "Building codes (sunlight, daylight, fire safety and parking)".to_owned(),
                status: GateStatus::Pass,
                blocking: false,
                summary: "Building code checks are disabled in project settings.".to_owned(),
                details: json!({ "enabled": false, "report": report }),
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

    // Pair like observations worst-first. A stair can have several failing
    // flights sharing a single entity ID, so a set of keys loses information.
    let mut base_by_key: BTreeMap<String, Vec<&NormFindingItem>> = BTreeMap::new();
    for f in base_report
        .findings
        .iter()
        .filter(|f| f.severity == NormStatus::Fail)
    {
        base_by_key.entry(finding_key(f)).or_default().push(f);
    }
    for list in base_by_key.values_mut() {
        list.sort_by(|a, b| deficit(a).total_cmp(&deficit(b)));
    }
    let mut failures: Vec<_> = head_report
        .findings
        .iter()
        .filter(|f| f.severity == NormStatus::Fail)
        .collect();
    failures.sort_by(|a, b| deficit(b).total_cmp(&deficit(a)));
    let mut regressions = Vec::new();
    let mut baseline_failures = Vec::new();
    let mut worsened = Vec::new();
    let mut waived = Vec::new();
    for f in failures {
        let prior = base_by_key.get_mut(&finding_key(f)).and_then(Vec::pop);
        if is_rule_waived(&f.rule_code, &f.entity_ids, standards) {
            waived.push(f);
        } else if let Some(old) = prior {
            if deficit(f) > deficit(old) + 1e-6 {
                worsened.push(json!({"before":old,"after":f}));
                regressions.push(f.clone());
            } else {
                baseline_failures.push(f.clone());
            }
        } else {
            regressions.push(f.clone());
        }
    }
    let mut warn_count = 0;
    for finding in head_report
        .findings
        .iter()
        .filter(|f| f.severity == NormStatus::Warn)
    {
        if is_rule_waived(&finding.rule_code, &finding.entity_ids, standards) {
            waived.push(finding);
        } else {
            warn_count += 1;
        }
    }
    let waived_count = waived.len();
    let resolved_count: usize = base_by_key.values().map(Vec::len).sum();
    let blocking_items: Vec<_> = regressions
        .iter()
        .filter(|_| cfg.block_on_regressions)
        .chain(baseline_failures.iter().filter(|_| cfg.block_on_baseline))
        .collect();
    let will_block = !blocking_items.is_empty();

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
                        (Some(m), Some(l)) => format!(" (measured {m:.2}, required {l:.2})"),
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

    let status = if will_block {
        GateStatus::Fail
    } else if warn_count > 0 || !regressions.is_empty() || !baseline_failures.is_empty() {
        GateStatus::Warn
    } else {
        GateStatus::Pass
    };
    let summary = if head_report.overall_status == NormStatus::NotApplicable {
        "No applicable checks for this model".into()
    } else {
        format!(
            "New {}, worsened {}, existing {}, warnings {}, resolved {}, waived {}",
            regressions.len() - worsened.len(),
            worsened.len(),
            baseline_failures.len(),
            warn_count,
            resolved_count,
            waived_count
        )
    };

    let gate = GateResult {
        id: "norms".to_owned(),
        name: "Building codes (sunlight, daylight, fire safety and parking)".to_owned(),
        status,
        blocking: cfg.block_on_regressions || cfg.block_on_baseline,
        summary,
        details: json!({
            "report": head_report,
            "regressions": regressions,
            "baselineFailures": baseline_failures,
            "worsened":worsened,
            "waived":waived,
            "warningCount":warn_count,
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
