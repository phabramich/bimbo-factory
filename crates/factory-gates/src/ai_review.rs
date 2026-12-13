use std::collections::BTreeMap;
use std::env;
use std::time::Duration;

use bimbo_engine::{detect_clashes, ClashReport};
use bimbo_intents::{compile_intent, Intent, ResizeStoreyMode, SequentialIdGenerator};
use bimbo_schema::{
    apply_patch, polygon_area, validate_model, BimboModel, Entity, EntityId, ModelIndex, Point2,
    Polygon2, Region2, SpaceFunction,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clashes::{clash_key, DeltaClashReport};
use crate::standards::StandardFinding;
use crate::tep::TepDiff;
use factory_vcs::{
    resolve_storey_id, ActorType, NewBotThread, ReviewAnchor, ReviewSeverity, ReviewSource,
    SemanticDiff, StandardsConfig,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReviewNote {
    pub discipline: String,
    pub severity: ReviewSeverity,
    pub title: String,
    pub body: String,
    pub entity_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<[f64; 3]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReviewOutput {
    pub mode: String,
    pub summary: String,
    pub notes: Vec<AiReviewNote>,
    pub threads: Vec<NewBotThread>,
}

pub fn dry_run_intent(model: &BimboModel, intent: &Intent) -> Option<BimboModel> {
    let mut id_gen = SequentialIdGenerator::new();
    let compiled = compile_intent(model, intent, "dry-run", &mut id_gen).ok()?;
    let next = apply_patch(model, &compiled.patch).ok()?;
    validate_model(&next).ok()?;
    Some(next)
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

// Scaling the XY envelope of an irregular room can erase arcs, distort
// openings or leave a local pinch point. Offer a manual review instead.
fn editable_rectangle(region: &Region2) -> Option<&Polygon2> {
    let Region2::Polygon(poly) = region else {
        return None;
    };
    if poly.outer.len() != 4 || !poly.holes.is_empty() {
        return None;
    }
    poly.outer
        .iter()
        .zip(poly.outer.iter().cycle().skip(1))
        .all(|(a, b)| (a[0] - b[0]).abs() < 1e-8 || (a[1] - b[1]).abs() < 1e-8)
        .then_some(poly)
}

fn safe_space_fix(model: &BimboModel, intent: &Intent) -> Option<()> {
    let Intent::UpdateSpace { id, .. } = intent else {
        return None;
    };
    let next = dry_run_intent(model, intent)?;
    if bimbo_intents::check_model(&next)
        .iter()
        .any(|d| d.code == "OVERLAPPING_SPACES" && d.entity_ids.contains(id))
    {
        return None;
    }
    Some(())
}

fn space_bbox(poly: &Polygon2) -> Option<(f64, f64, f64, f64)> {
    if poly.outer.is_empty() {
        return None;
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
    Some((min_x, min_y, max_x, max_y))
}

fn scale_polygon_about(poly: &Polygon2, cx: f64, cy: f64, sx: f64, sy: f64) -> Polygon2 {
    let scale_ring = |ring: &[Point2]| -> Vec<Point2> {
        ring.iter()
            .map(|p| [round4(cx + (p[0] - cx) * sx), round4(cy + (p[1] - cy) * sy)])
            .collect()
    };
    Polygon2 {
        outer: scale_ring(&poly.outer),
        holes: poly.holes.iter().map(|h| scale_ring(h)).collect(),
    }
}

pub fn suggest_standard_fix(
    model: &BimboModel,
    finding: &StandardFinding,
    cfg: &StandardsConfig,
) -> Option<(Value, String)> {
    match finding.rule_code.as_str() {
        "STOREY_HEIGHT_TOO_LOW" | "STOREY_HEIGHT_TOO_HIGH" => {
            let storey_id = finding.entity_ids.first()?.clone();
            let Entity::Storey(storey) = model.entities.get(&storey_id)?.as_ref() else {
                return None;
            };
            let target_h = if finding.rule_code == "STOREY_HEIGHT_TOO_LOW" {
                cfg.min_storey_height_m.max(3.0)
            } else {
                (cfg.max_storey_height_m - 0.2).max(cfg.min_storey_height_m)
            };
            if (storey.height - target_h).abs() < 1e-4 {
                return None;
            }
            let intent = Intent::ResizeStorey {
                storey_id,
                new_elevation: None,
                new_height: Some(round4(target_h)),
                mode: ResizeStoreyMode::CascadeAbove,
            };
            dry_run_intent(model, &intent)?;
            let val = serde_json::to_value(&intent).ok()?;
            Some((val, format!("Изменить высоту этажа до {target_h:.2} м")))
        }
        "CORRIDOR_TOO_NARROW" => {
            let space_id = finding.entity_ids.first()?.clone();
            let Entity::Space(space) = model.entities.get(&space_id)?.as_ref() else {
                return None;
            };
            let poly = editable_rectangle(&space.geometry)?;
            let (min_x, min_y, max_x, max_y) = space_bbox(poly)?;
            let dx = max_x - min_x;
            let dy = max_y - min_y;
            let target_w = (cfg.min_corridor_width_m + 0.1).max(1.5);
            let (sx, sy) = if dx <= dy {
                let factor = (target_w / dx.max(0.2)).max(1.0);
                (factor, 1.0)
            } else {
                let factor = (target_w / dy.max(0.2)).max(1.0);
                (1.0, factor)
            };
            let cx = 0.5 * (min_x + max_x);
            let cy = 0.5 * (min_y + max_y);
            let next_poly = scale_polygon_about(poly, cx, cy, sx, sy);
            let intent = Intent::UpdateSpace {
                id: space_id,
                name: None,
                function: None,
                number: None,
                geometry: Some(Region2::Polygon(next_poly)),
                base_offset: None,
                height: None,
                unheated: None,
                meta: None,
            };
            safe_space_fix(model, &intent)?;
            let val = serde_json::to_value(&intent).ok()?;
            Some((val, format!("Расширить коридор до {target_w:.2} м")))
        }
        "ROOM_AREA_TOO_SMALL" => {
            let space_id = finding.entity_ids.first()?.clone();
            let Entity::Space(space) = model.entities.get(&space_id)?.as_ref() else {
                return None;
            };
            let func_key = serde_json::to_value(space.function)
                .ok()
                .and_then(|v| v.as_str().map(ToOwned::to_owned))?;
            let min_area = *cfg.min_area_by_function.get(&func_key)?;
            let poly = editable_rectangle(&space.geometry)?;
            let cur_area = space.geometry.area();
            if cur_area <= 1e-4 {
                return None;
            }
            let (min_x, min_y, max_x, max_y) = space_bbox(poly)?;
            let cx = 0.5 * (min_x + max_x);
            let cy = 0.5 * (min_y + max_y);
            let target_area = min_area * 1.08;
            let scale_iso = (target_area / cur_area).sqrt().max(1.02);
            let scale_linear = (target_area / cur_area).max(1.04);

            for (sx, sy) in [
                (scale_iso, scale_iso),
                (scale_linear, 1.0),
                (1.0, scale_linear),
            ] {
                let next_poly = scale_polygon_about(poly, cx, cy, sx, sy);
                if polygon_area(&next_poly) < min_area {
                    continue;
                }
                let intent = Intent::UpdateSpace {
                    id: space_id.clone(),
                    name: None,
                    function: None,
                    number: None,
                    geometry: Some(Region2::Polygon(next_poly)),
                    base_offset: None,
                    height: None,
                    unheated: None,
                    meta: None,
                };
                if safe_space_fix(model, &intent).is_some() {
                    let val = serde_json::to_value(&intent).ok()?;
                    return Some((
                        val,
                        format!("Увеличить площадь помещения до ≥ {min_area:.1} м²"),
                    ));
                }
            }
            None
        }
        _ => None,
    }
}

pub fn suggest_mep_clash_fix(model: &BimboModel, clash: &ClashReport) -> Option<(Value, String)> {
    let seg_id = match (
        model.entities.get(&clash.entity_a).map(AsRef::as_ref),
        model.entities.get(&clash.entity_b).map(AsRef::as_ref),
    ) {
        (Some(Entity::MepSegment(seg)), _) => seg.id.clone(),
        (_, Some(Entity::MepSegment(seg))) => seg.id.clone(),
        _ => return None,
    };

    let Entity::MepSegment(seg) = model.entities.get(&seg_id)?.as_ref() else {
        return None;
    };
    let Entity::MepNode(start_node) = model.entities.get(&seg.start_node_id)?.as_ref() else {
        return None;
    };
    let Entity::MepNode(end_node) = model.entities.get(&seg.end_node_id)?.as_ref() else {
        return None;
    };

    let base_clashes = detect_clashes(model, 0.0);
    let target_key = clash_key(clash);

    let candidates: [[f64; 3]; 12] = [
        [0.0, 0.0, -0.45],
        [0.0, 0.0, 0.45],
        [0.0, 0.85, 0.0],
        [0.0, -0.85, 0.0],
        [0.85, 0.0, 0.0],
        [-0.85, 0.0, 0.0],
        [0.0, 0.0, -0.75],
        [0.0, 1.3, 0.0],
        [0.0, -1.3, 0.0],
        [1.3, 0.0, 0.0],
        [0.0, 0.0, 1.4],
        [0.0, 0.0, -1.4],
    ];

    for delta in candidates {
        let mut items = Vec::new();
        let mut moved_any = false;
        for node in [start_node, end_node] {
            if node.port_ref.is_some() {
                continue;
            }
            moved_any = true;
            items.push(bimbo_intents::BatchItem {
                as_ref: None,
                intent: Box::new(Intent::UpdateMepNode {
                    id: node.id.clone(),
                    name: None,
                    position: Some([
                        round4(node.position[0] + delta[0]),
                        round4(node.position[1] + delta[1]),
                        round4(node.position[2] + delta[2]),
                    ]),
                    kind: None,
                    storey_id: None,
                    port_ref: None,
                    fitting_instance_id: None,
                    meta: None,
                }),
            });
        }
        if !moved_any {
            for node in [start_node, end_node] {
                items.push(bimbo_intents::BatchItem {
                    as_ref: None,
                    intent: Box::new(Intent::UpdateMepNode {
                        id: node.id.clone(),
                        name: None,
                        position: Some([
                            round4(node.position[0] + delta[0]),
                            round4(node.position[1] + delta[1]),
                            round4(node.position[2] + delta[2]),
                        ]),
                        kind: None,
                        storey_id: None,
                        port_ref: None,
                        fitting_instance_id: None,
                        meta: None,
                    }),
                });
            }
        }
        let batch = Intent::Batch { items };
        let Some(candidate_model) = dry_run_intent(model, &batch) else {
            continue;
        };
        let next_clashes = detect_clashes(&candidate_model, 0.0);
        let pair_still_present = next_clashes.iter().any(|c| clash_key(c) == target_key);
        if !pair_still_present && next_clashes.len() < base_clashes.len() {
            let val = serde_json::to_value(&batch).ok()?;
            let label = format!(
                "Сместить трассу ОВ (Δ=[{:.2}, {:.2}, {:.2}] м)",
                delta[0], delta[1], delta[2]
            );
            return Some((val, label));
        }
    }
    None
}

fn find_model_focus_point(
    head: &BimboModel,
    diff: &SemanticDiff,
) -> (Option<[f64; 3]>, Vec<EntityId>, Option<EntityId>) {
    let index = ModelIndex::build(head);
    for added in &diff.added {
        if let Some(aabb) = added.aabb {
            return (
                Some([
                    0.5 * (aabb.min[0] + aabb.max[0]),
                    0.5 * (aabb.min[1] + aabb.max[1]),
                    0.5 * (aabb.min[2] + aabb.max[2]),
                ]),
                vec![added.id.clone()],
                added.storey_id.clone(),
            );
        }
    }
    for mod_item in &diff.modified {
        if let Some(aabb) = mod_item.aabb {
            return (
                Some([
                    0.5 * (aabb.min[0] + aabb.max[0]),
                    0.5 * (aabb.min[1] + aabb.max[1]),
                    0.5 * (aabb.min[2] + aabb.max[2]),
                ]),
                vec![mod_item.id.clone()],
                mod_item.storey_id.clone(),
            );
        }
    }
    for id in head.entities.keys() {
        if let Some(aabb) = index.world_aabb(id) {
            return (
                Some([
                    0.5 * (aabb.min[0] + aabb.max[0]),
                    0.5 * (aabb.min[1] + aabb.max[1]),
                    0.5 * (aabb.min[2] + aabb.max[2]),
                ]),
                vec![id.clone()],
                resolve_storey_id(&index, id),
            );
        }
    }
    (None, Vec::new(), None)
}

#[derive(Deserialize)]
struct LlmChatResp {
    choices: Vec<LlmChoice>,
}

#[derive(Deserialize)]
struct LlmChoice {
    message: LlmMsg,
}

#[derive(Deserialize)]
struct LlmMsg {
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmReviewPayload {
    #[serde(default)]
    notes: Vec<LlmReviewItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmReviewItem {
    discipline: Option<String>,
    severity: Option<String>,
    title: String,
    body: String,
    #[serde(default)]
    entity_ids: Vec<String>,
}

fn call_optional_llm(
    diff: &SemanticDiff,
    tep: &TepDiff,
    clashes: &DeltaClashReport,
    standards_findings: &[StandardFinding],
) -> Option<Vec<LlmReviewItem>> {
    let api_key = env::var("FACTORY_LLM_API_KEY")
        .or_else(|_| env::var("OPENAI_API_KEY"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())?;
    let base_url = env::var("FACTORY_LLM_BASE_URL")
        .unwrap_or_else(|_| "https://api.openai.com/v1".to_owned())
        .trim_end_matches('/')
        .to_owned();
    let model = env::var("FACTORY_LLM_MODEL").unwrap_or_else(|_| "gpt-4o-mini".to_owned());

    let context = json!({
        "diffSummary": diff.summary,
        "addedIds": diff.added.iter().take(20).map(|a| &a.id).collect::<Vec<_>>(),
        "modifiedIds": diff.modified.iter().take(20).map(|m| &m.id).collect::<Vec<_>>(),
        "tep": {
            "grossFloorAreaM2": tep.gross_floor_area_m2,
            "residentialAreaM2": tep.residential_area_m2,
            "commonAreaM2": tep.common_area_m2,
            "efficiencyK1": tep.efficiency_k1,
        },
        "newClashesCount": clashes.new_clashes.len(),
        "standardsFindings": standards_findings.iter().take(15).map(|f| json!({
            "rule": f.rule_code,
            "message": f.message,
            "entityIds": f.entity_ids,
        })).collect::<Vec<_>>(),
    });

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let url = format!("{base_url}/chat/completions");
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {api_key}"))
        .set("Content-Type", "application/json")
        .send_json(json!({
            "model": model,
            "temperature": 0.2,
            "response_format": { "type": "json_object" },
            "messages": [
                {
                    "role": "system",
                    "content": "Ты строгий AI-ревьювер строительной BIM-модели в девелоперской компании. Ответь JSON вида {\"notes\":[{\"discipline\":\"АР|КР|ОВ|Продукт\",\"severity\":\"warning|suggestion|info\",\"title\":\"...\",\"body\":\"...\",\"entityIds\":[\"...\"]}]} (до 3 кратких замечаний на русском)."
                },
                {
                    "role": "user",
                    "content": serde_json::to_string(&context).ok()?
                }
            ]
        }))
        .ok()?;
    let parsed: LlmChatResp = resp.into_json().ok()?;
    let content = parsed.choices.first()?.message.content.as_deref()?;
    let payload: LlmReviewPayload = serde_json::from_str(content).ok()?;
    Some(payload.notes)
}

pub fn run_ai_review(
    _base: &BimboModel,
    head: &BimboModel,
    diff: &SemanticDiff,
    tep: &TepDiff,
    clashes: &DeltaClashReport,
    standards_findings: &[StandardFinding],
    _standards_cfg: &StandardsConfig,
) -> AiReviewOutput {
    let index = ModelIndex::build(head);
    let mut notes = Vec::new();
    let mut threads = Vec::new();

    // 1. Product / TEP Critic (always active).
    let (focus_pt, focus_ids, focus_storey) = find_model_focus_point(head, diff);
    let mut func_parts = Vec::new();
    for (func, delta) in &tep.area_by_function {
        if delta.delta.abs() > 0.05 {
            func_parts.push(format!("{func}: {:+.1} м²", delta.delta));
        }
    }
    let func_summary = if func_parts.is_empty() {
        "без изменения площадей помещений".to_owned()
    } else {
        func_parts.join(", ")
    };

    let blocking_standards = standards_findings.iter().filter(|f| f.blocking).count();
    let mut recommendations = Vec::new();
    if !clashes.new_clashes.is_empty() {
        recommendations.push(format!(
            "устранить {} новых 3D-коллизий (доступны авто-фиксы в 1 клик)",
            clashes.new_clashes.len()
        ));
    }
    if blocking_standards > 0 {
        recommendations.push(format!(
            "закрыть {blocking_standards} нарушений корпоративных стандартов"
        ));
    }

    let mut space_count_by_func: BTreeMap<String, usize> = BTreeMap::new();
    for ent in head.entities.values() {
        if let Entity::Space(sp) = ent.as_ref() {
            if matches!(
                sp.function,
                SpaceFunction::Living | SpaceFunction::Bedroom | SpaceFunction::Kitchen
            ) {
                let k = serde_json::to_value(sp.function)
                    .ok()
                    .and_then(|v| v.as_str().map(ToOwned::to_owned))
                    .unwrap_or_else(|| "other".to_owned());
                *space_count_by_func.entry(k).or_insert(0) += 1;
            }
        }
    }

    let product_body = format!(
        "Оценка продуктового эффекта (ТЭП):\n\
         • Поэтажная площадь (GFA): {:.1} м² ({:+.1} м²)\n\
         • Жилое использование: {:.1} м² ({:+.1} м²)\n\
         • Общее пользование: {:.1} м² ({:+.1} м²)\n\
         • Коэффициент выхода K1: {:.3} ({:+.3})\n\
         • Изменения по функциям: {}.\n\n\
         Рекомендация AI-ревьювера: {}.",
        tep.gross_floor_area_m2.head,
        tep.gross_floor_area_m2.delta,
        tep.residential_area_m2.head,
        tep.residential_area_m2.delta,
        tep.common_area_m2.head,
        tep.common_area_m2.delta,
        tep.efficiency_k1.head,
        tep.efficiency_k1.delta,
        func_summary,
        if recommendations.is_empty() {
            "критических замечаний нет, модель соответствует стандартам и готова к проверке человеком и merge"
                .to_owned()
        } else {
            recommendations.join("; ")
        }
    );

    let tep_severity = if tep.efficiency_k1.delta < -0.02 {
        ReviewSeverity::Warning
    } else if recommendations.is_empty() {
        ReviewSeverity::Info
    } else {
        ReviewSeverity::Suggestion
    };

    notes.push(AiReviewNote {
        discipline: "Продукт / ТЭП".to_owned(),
        severity: tep_severity,
        title: format!(
            "AI-продуктолог: K1 = {:.3} ({:+.3}), жилая {:+.1} м²",
            tep.efficiency_k1.head, tep.efficiency_k1.delta, tep.residential_area_m2.delta
        ),
        body: product_body.clone(),
        entity_ids: focus_ids.clone(),
        point: focus_pt,
    });

    threads.push(NewBotThread {
        bot_key: "aiReviewer:TEP_SUMMARY".to_owned(),
        source: ReviewSource::AiReviewer,
        severity: tep_severity,
        title: format!(
            "AI-продуктолог: ТЭП и эффективность K1 = {:.3} ({:+.3})",
            tep.efficiency_k1.head, tep.efficiency_k1.delta
        ),
        rule_code: Some("AI_TEP_SUMMARY".to_owned()),
        anchor: ReviewAnchor {
            entity_ids: focus_ids,
            point: focus_pt,
            storey_id: focus_storey,
        },
        body: product_body,
        author: "product-ai-reviewer".to_owned(),
        actor_type: ActorType::AiAgent,
        suggested_intent: None,
        suggested_fix_label: None,
    });

    // 2. Optional live LLM augmentation if API key is configured.
    let mut mode = "deterministic-heuristic".to_owned();
    if let Some(llm_notes) = call_optional_llm(diff, tep, clashes, standards_findings) {
        mode = "llm+deterministic".to_owned();
        for (idx, item) in llm_notes.into_iter().take(3).enumerate() {
            let sev = match item.severity.as_deref() {
                Some("warning") => ReviewSeverity::Warning,
                Some("info") => ReviewSeverity::Info,
                _ => ReviewSeverity::Suggestion,
            };
            let first_pt = item.entity_ids.iter().find_map(|id| {
                index.world_aabb(id).map(|b| {
                    [
                        0.5 * (b.min[0] + b.max[0]),
                        0.5 * (b.min[1] + b.max[1]),
                        0.5 * (b.min[2] + b.max[2]),
                    ]
                })
            });
            let first_storey = item
                .entity_ids
                .first()
                .and_then(|id| resolve_storey_id(&index, id));
            let disc = item.discipline.unwrap_or_else(|| "AI Critic".to_owned());

            notes.push(AiReviewNote {
                discipline: disc.clone(),
                severity: sev,
                title: item.title.clone(),
                body: item.body.clone(),
                entity_ids: item.entity_ids.clone(),
                point: first_pt,
            });
            threads.push(NewBotThread {
                bot_key: format!("aiReviewer:LLM_{idx}"),
                source: ReviewSource::AiReviewer,
                severity: sev,
                title: format!("[{disc}] {}", item.title),
                rule_code: Some(format!("AI_LLM_{idx}")),
                anchor: ReviewAnchor {
                    entity_ids: item.entity_ids,
                    point: first_pt,
                    storey_id: first_storey,
                },
                body: item.body,
                author: "llm-architect-critic".to_owned(),
                actor_type: ActorType::AiAgent,
                suggested_intent: None,
                suggested_fix_label: None,
            });
        }
    }

    let summary = if recommendations.is_empty() {
        format!(
            "AI-ревью завершено ({mode}): жилое использование {:+.1} м², K1 {:.3}. Замечаний-блокеров нет.",
            tep.residential_area_m2.delta, tep.efficiency_k1.head
        )
    } else {
        format!(
            "AI-ревью ({mode}): {}; жилое использование {:+.1} м².",
            recommendations.join(", "),
            tep.residential_area_m2.delta
        )
    };

    AiReviewOutput {
        mode,
        summary,
        notes,
        threads,
    }
}
