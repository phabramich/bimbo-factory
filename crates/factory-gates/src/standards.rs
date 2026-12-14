use std::collections::BTreeSet;

use bimbo_engine::{coordination_report, corridor_clear_width_m};
use bimbo_intents::{check_model, DiagnosticSeverity};
use bimbo_schema::{BimboModel, Entity, EntityId, ModelIndex, SpaceFunction};
use factory_vcs::{resolve_storey_id, ReviewSeverity, SemanticDiff, StandardsConfig};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandardFinding {
    pub rule_code: String,
    pub severity: ReviewSeverity,
    pub title: String,
    pub message: String,
    pub entity_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    pub introduced_in_mr: bool,
    pub blocking: bool,
}

fn aabb_center(index: &ModelIndex<'_>, ids: &[EntityId]) -> Option<[f64; 3]> {
    for id in ids {
        if let Some(aabb) = index.world_aabb(id) {
            return Some([
                0.5 * (aabb.min[0] + aabb.max[0]),
                0.5 * (aabb.min[1] + aabb.max[1]),
                0.5 * (aabb.min[2] + aabb.max[2]),
            ]);
        }
    }
    None
}

fn function_key(func: SpaceFunction) -> String {
    serde_json::to_value(func)
        .ok()
        .and_then(|v| v.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "other".to_owned())
}

// A projected extent is an upper bound on clear width. For a rectangle
// the normal to its long edge gives the exact width at any rotation.
fn corridor_width_bound_m(poly: &bimbo_schema::Polygon2) -> f64 {
    if poly.outer.is_empty() {
        return 0.0;
    }
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in &poly.outer {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let mut width = (max_x - min_x).min(max_y - min_y).max(0.0);
    let edges = poly.outer.iter().zip(poly.outer.iter().cycle().skip(1));
    let longest = edges
        .map(|(a, b)| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            (dx.hypot(dy), dx, dy, a)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((length, dx, dy, a)) = longest.filter(|e| e.0 > 1e-9) {
        let (mut lo, mut hi) = (0.0_f64, 0.0_f64);
        for p in &poly.outer {
            let offset = (dx * (p[1] - a[1]) - dy * (p[0] - a[0])) / length;
            lo = lo.min(offset);
            hi = hi.max(offset);
        }
        width = width.min(hi - lo);
    }
    width
}

pub fn is_rule_waived(rule_code: &str, entity_ids: &[EntityId], config: &StandardsConfig) -> bool {
    let now = factory_vcs::store::now_ms();
    config.waivers.iter().any(|w| {
        w.expires_at_ms.is_none_or(|exp| exp > now)
            && w.rule_code == rule_code
            && w.entity_id
                .as_deref()
                .is_none_or(|id| entity_ids.iter().any(|e| e == id))
    })
}

pub fn evaluate_standards(
    head: &BimboModel,
    diff: &SemanticDiff,
    config: &StandardsConfig,
) -> Vec<StandardFinding> {
    let index = ModelIndex::build(head);
    let touched: BTreeSet<EntityId> = diff.touched_ids();
    let mut findings = Vec::new();

    for entity in head.entities.values() {
        match entity.as_ref() {
            Entity::Storey(storey) => {
                let is_touched = touched.contains(&storey.id);
                let ids = vec![storey.id.clone()];
                let pt = aabb_center(&index, &ids).or(Some([
                    0.0,
                    0.0,
                    storey.elevation + 0.5 * storey.height,
                ]));

                if storey.height < config.min_storey_height_m - 1e-4 {
                    findings.push(StandardFinding {
                        rule_code: "STOREY_HEIGHT_TOO_LOW".to_owned(),
                        severity: ReviewSeverity::Blocker,
                        title: format!("Высота этажа «{}» ниже стандарта", storey.name),
                        message: format!(
                            "Высота этажа '{}' ({:.2} м) меньше минимально допустимой по корпоративному стандарту ({:.2} м).",
                            storey.name, storey.height, config.min_storey_height_m
                        ),
                        entity_ids: ids,
                        point: pt,
                        storey_id: Some(storey.id.clone()),
                        introduced_in_mr: is_touched,
                        blocking: true,
                    });
                } else if storey.height > config.max_storey_height_m + 1e-4 {
                    findings.push(StandardFinding {
                        rule_code: "STOREY_HEIGHT_TOO_HIGH".to_owned(),
                        severity: ReviewSeverity::Blocker,
                        title: format!("Высота этажа «{}» выше стандарта", storey.name),
                        message: format!(
                            "Высота этажа '{}' ({:.2} м) превышает максимально допустимую ({:.2} м).",
                            storey.name, storey.height, config.max_storey_height_m
                        ),
                        entity_ids: ids,
                        point: pt,
                        storey_id: Some(storey.id.clone()),
                        introduced_in_mr: is_touched,
                        blocking: true,
                    });
                }
            }
            Entity::Space(space) => {
                let is_touched = touched.contains(&space.id)
                    || space
                        .parent
                        .as_ref()
                        .is_some_and(|pid| touched.contains(pid));
                let area = space.geometry.area();
                let ids = vec![space.id.clone()];
                let pt = aabb_center(&index, &ids);
                let storey_id = resolve_storey_id(&index, &space.id);

                if space.function == SpaceFunction::Corridor {
                    let poly = space.geometry.to_polygon(0.002);
                    let width = if poly.outer.len() == 4 && poly.holes.is_empty() {
                        corridor_width_bound_m(&poly)
                    } else {
                        corridor_clear_width_m(&poly)
                    };
                    if width < config.min_corridor_width_m - 1e-4 {
                        findings.push(StandardFinding {
                            rule_code: "CORRIDOR_TOO_NARROW".to_owned(),
                            severity: ReviewSeverity::Blocker,
                            title: format!("Узкий коридор «{}»", space.name),
                            message: format!(
                                "Ширина коридора «{}» по контуру не превышает {:.2} м. Корпоративный минимум — {:.2} м.",
                                space.name, width, config.min_corridor_width_m
                            ),
                            entity_ids: ids.clone(),
                            point: pt,
                            storey_id: storey_id.clone(),
                            introduced_in_mr: is_touched,
                            blocking: true,
                        });
                    }
                }

                let func_key = function_key(space.function);
                if let Some(&min_area) = config.min_area_by_function.get(&func_key) {
                    if area < min_area - 1e-4 {
                        findings.push(StandardFinding {
                            rule_code: "ROOM_AREA_TOO_SMALL".to_owned(),
                            severity: ReviewSeverity::Blocker,
                            title: format!("Площадь помещения «{}» ниже нормы", space.name),
                            message: format!(
                                "Помещение '{}' ({}) имеет площадь {:.2} м² при минимальном корпоративном стандарте {:.2} м².",
                                space.name, func_key, area, min_area
                            ),
                            entity_ids: ids,
                            point: pt,
                            storey_id,
                            introduced_in_mr: is_touched,
                            blocking: true,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    if config.require_mep_connected {
        if let Ok(coord) = coordination_report(head, None) {
            for sys in &coord.systems {
                if sys.connected_components.len() > 1 {
                    let mut ids = vec![sys.id.clone()];
                    if let Some(first_seg) = sys.segment_ids.first() {
                        ids.push(first_seg.clone());
                    }
                    let pt = aabb_center(&index, &sys.segment_ids);
                    let storey_id = sys
                        .segment_ids
                        .first()
                        .and_then(|sid| resolve_storey_id(&index, sid));
                    let is_touched = touched.contains(&sys.id)
                        || sys.segment_ids.iter().any(|s| touched.contains(s));
                    findings.push(StandardFinding {
                        rule_code: "MEP_DISCONNECTED".to_owned(),
                        severity: ReviewSeverity::Blocker,
                        title: format!("Разорвана инженерная сеть «{}»", sys.name),
                        message: format!(
                            "Система '{}' разбита на {} несвязанных компонент(ы). Все участки трассы должны быть соединены.",
                            sys.name,
                            sys.connected_components.len()
                        ),
                        entity_ids: ids,
                        point: pt,
                        storey_id,
                        introduced_in_mr: is_touched,
                        blocking: true,
                    });
                }
            }
        }
    }

    if config.include_soft_diagnostics {
        for diag in check_model(head) {
            let severity = match diag.severity {
                DiagnosticSeverity::Error => ReviewSeverity::Blocker,
                DiagnosticSeverity::Warning => ReviewSeverity::Warning,
                DiagnosticSeverity::Info => ReviewSeverity::Info,
            };
            let is_touched = diag.entity_ids.iter().any(|id| touched.contains(id));
            let pt = aabb_center(&index, &diag.entity_ids);
            let storey_id = diag
                .entity_ids
                .first()
                .and_then(|id| resolve_storey_id(&index, id));
            findings.push(StandardFinding {
                rule_code: format!("SOFT_{}", diag.code),
                severity,
                title: format!("BIMbo Check: {}", diag.code),
                message: diag.message,
                entity_ids: diag.entity_ids,
                point: pt,
                storey_id,
                introduced_in_mr: is_touched,
                blocking: config.block_on_soft_diagnostics
                    && matches!(
                        diag.severity,
                        DiagnosticSeverity::Error | DiagnosticSeverity::Warning
                    ),
            });
        }
    }

    findings.retain(|f| {
        !is_rule_waived(&f.rule_code, &f.entity_ids, config)
            && (!config.block_only_new_standard_violations || f.introduced_in_mr || !f.blocking)
    });
    findings
}
