use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use bimbo_engine::detect_clashes;
use bimbo_intents::{compile_intent, Intent, UuidIdGenerator};
use bimbo_schema::{
    apply_patch, transform_point2, validate_model, Entity, EntityId, EntityMeta, ModelIndex,
    OpeningKind, OpeningPlacement, Polygon2, Region2,
};
use factory_vcs::{
    resolve_storey_id, ActorType, CommitRecord, MergeRequestStatus, OpeningTaskRecord,
    OpeningTaskStatus, VcsError,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::FactoryApiError;
use crate::routes::commit_compiled_to_workspace;
use crate::state::FactoryState;

fn default_margin_m() -> f64 {
    0.05
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateOpeningTasksRequest {
    #[serde(default = "default_margin_m")]
    pub margin_m: f64,
    #[serde(default)]
    pub actor: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideOpeningTaskRequest {
    pub status: OpeningTaskStatus,
    #[serde(default)]
    pub decided_by: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOpeningTasksRequest {
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default = "default_true")]
    pub commit: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOpeningTasksResponse {
    pub applied_count: usize,
    pub tasks: Vec<OpeningTaskRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitRecord>,
}

pub async fn list_opening_tasks(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
) -> Result<Json<Vec<OpeningTaskRecord>>, FactoryApiError> {
    let vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let _mr = vcs.get_mr_by_number(&repo.id, number)?;
    Ok(Json(vcs.list_opening_tasks(&repo.id, number)?))
}

pub async fn generate_opening_tasks(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    req: Option<Json<GenerateOpeningTasksRequest>>,
) -> Result<Json<Vec<OpeningTaskRecord>>, FactoryApiError> {
    let body = req.map(|r| r.0).unwrap_or(GenerateOpeningTasksRequest {
        margin_m: default_margin_m(),
        actor: None,
    });
    let margin = body.margin_m.clamp(0.01, 0.5);
    let actor = body.actor.unwrap_or_else(|| "opening-bot".to_owned());

    let repo_id = {
        let vcs = state.lock_vcs()?;
        vcs.get_repo_by_slug(&slug)?.id
    };
    let standards = {
        let vcs = state.lock_vcs()?;
        vcs.get_standards(&repo_id)?
    };
    let ctx = state.resolve_mr_models(&repo_id, number, false)?;
    let model = &ctx.eval_head_model;
    let index = ModelIndex::build(model);
    let clashes = detect_clashes(model, standards.clearance_m);

    let mut vcs = state.lock_vcs()?;
    for clash in clashes {
        let a_ent = model.entities.get(&clash.entity_a);
        let b_ent = model.entities.get(&clash.entity_b);
        let (Some(ea), Some(eb)) = (a_ent, b_ent) else {
            continue;
        };
        let (mep_id, host_id, host_kind) = match (ea.as_ref(), eb.as_ref()) {
            (Entity::MepSegment(_), Entity::Wall(_)) => (&clash.entity_a, &clash.entity_b, "wall"),
            (Entity::Wall(_), Entity::MepSegment(_)) => (&clash.entity_b, &clash.entity_a, "wall"),
            (Entity::MepSegment(_), Entity::Slab(_)) => (&clash.entity_a, &clash.entity_b, "slab"),
            (Entity::Slab(_), Entity::MepSegment(_)) => (&clash.entity_b, &clash.entity_a, "slab"),
            _ => continue,
        };
        let mep_bb = index.world_aabb(mep_id);
        let (w_m, h_m) = match mep_bb {
            Some(bb) if host_kind == "wall" => {
                let horiz = (bb.max[0] - bb.min[0]).min(bb.max[1] - bb.min[1]);
                let vert = bb.max[2] - bb.min[2];
                (
                    (horiz + 2.0 * margin).clamp(0.15, 2.4),
                    (vert + 2.0 * margin).clamp(0.15, 2.4),
                )
            }
            Some(bb) => (
                ((bb.max[0] - bb.min[0]) + 2.0 * margin).clamp(0.15, 2.4),
                ((bb.max[1] - bb.min[1]) + 2.0 * margin).clamp(0.15, 2.4),
            ),
            None => (0.30, 0.30),
        };
        let storey_id =
            resolve_storey_id(&index, host_id).or_else(|| resolve_storey_id(&index, mep_id));
        vcs.upsert_opening_task(
            &repo_id,
            number,
            mep_id,
            host_id,
            host_kind,
            storey_id.as_deref(),
            clash.point,
            (w_m * 1000.0).round() / 1000.0,
            (h_m * 1000.0).round() / 1000.0,
            margin,
            &actor,
        )?;
    }

    Ok(Json(vcs.list_opening_tasks(&repo_id, number)?))
}

pub async fn decide_opening_task(
    State(state): State<FactoryState>,
    Path((slug, number, task_id)): Path<(String, u64, String)>,
    Json(req): Json<DecideOpeningTaskRequest>,
) -> Result<Json<OpeningTaskRecord>, FactoryApiError> {
    let mut vcs = state.lock_vcs()?;
    let repo = vcs.get_repo_by_slug(&slug)?;
    let _mr = vcs.get_mr_by_number(&repo.id, number)?;
    let decided_by = req.decided_by.unwrap_or_else(|| "engineer".to_owned());
    let updated = vcs.decide_opening_task(
        &repo.id,
        number,
        &task_id,
        req.status,
        &decided_by,
        req.comment.as_deref(),
    )?;
    Ok(Json(updated))
}

pub async fn apply_opening_tasks(
    State(state): State<FactoryState>,
    Path((slug, number)): Path<(String, u64)>,
    req: Option<Json<ApplyOpeningTasksRequest>>,
) -> Result<Json<ApplyOpeningTasksResponse>, FactoryApiError> {
    let body = req.map(|r| r.0).unwrap_or(ApplyOpeningTasksRequest {
        actor: None,
        commit: true,
    });
    let actor = body.actor.unwrap_or_else(|| "opening-applier".to_owned());

    let (repo_id, mr, branch, tasks, mut model) = {
        let vcs = state.lock_vcs()?;
        let repo = vcs.get_repo_by_slug(&slug)?;
        let mr = vcs.get_mr_by_number(&repo.id, number)?;
        let branch = vcs.get_branch(&repo.id, &mr.source_branch)?;
        let tasks = vcs.list_opening_tasks(&repo.id, number)?;
        let live = state.engine.get_snapshot(&branch.workspace_doc_id)?;
        (repo.id, mr, branch, tasks, live)
    };

    if branch.protected {
        return Err(VcsError::ProtectedBranch(branch.name).into());
    }
    if mr.status != MergeRequestStatus::Open {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "MR_NOT_OPEN",
            "Невозможно применить задания к закрытому MR",
        ));
    }

    let approved: Vec<OpeningTaskRecord> = tasks
        .into_iter()
        .filter(|t| t.status == OpeningTaskStatus::Approved)
        .collect();
    if approved.is_empty() {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "NO_APPROVED_TASKS",
            "Нет согласованных заданий на отверстия для применения",
        ));
    }

    let mut applied_pairs: Vec<(String, EntityId)> = Vec::new();
    for task in &approved {
        let index = ModelIndex::build(&model);
        let Some(host_ent) = model.entities.get(&task.host_entity_id) else {
            continue;
        };
        let opening_id = format!("open:task:{}", Uuid::new_v4().simple());
        let placement = match host_ent.as_ref() {
            Entity::Wall(wall) => {
                let wall_len = wall.length();
                let wall_h = index.resolve_entity_height(host_ent).unwrap_or(3.0);
                let storey_wp = index
                    .storey_of(&wall.id)
                    .and_then(|sid| index.world_placement_of_storey(sid))
                    .unwrap_or_default();
                let inv_rot = -storey_wp.rotation_z;
                let (sr, cr) = inv_rot.sin_cos();
                let dx = task.point[0] - storey_wp.position[0];
                let dy = task.point[1] - storey_wp.position[1];
                let local_xy = [dx * cr - dy * sr, dx * sr + dy * cr];
                let p0 = wall.curve.start();
                let u = wall.curve.tangent_at_distance(0.0);
                let along = (local_xy[0] - p0[0]) * u[0] + (local_xy[1] - p0[1]) * u[1];
                let w = task.width_m.min((wall_len - 0.1).max(0.1)).max(0.1);
                let h = task.height_m.min((wall_h - 0.1).max(0.1)).max(0.1);
                let offset = (along - 0.5 * w).clamp(0.05, (wall_len - w - 0.05).max(0.05));
                let local_z = task.point[2] - (storey_wp.position[2] + wall.base_offset);
                let sill = (local_z - 0.5 * h).clamp(0.0, (wall_h - h).max(0.0));
                OpeningPlacement::Wall {
                    offset_along_axis: offset,
                    sill_height: sill,
                    width: w,
                    height: h,
                }
            }
            Entity::Slab(slab) => {
                let storey_wp = index
                    .storey_of(&slab.id)
                    .and_then(|sid| index.world_placement_of_storey(sid))
                    .unwrap_or_default();
                let inv_rot = -storey_wp.rotation_z;
                let (sr, cr) = inv_rot.sin_cos();
                let dx = task.point[0] - storey_wp.position[0];
                let dy = task.point[1] - storey_wp.position[1];
                let cx = dx * cr - dy * sr;
                let cy = dx * sr + dy * cr;
                let hx = 0.5 * task.width_m.max(0.15);
                let hy = 0.5 * task.height_m.max(0.15);
                let _ = transform_point2;
                OpeningPlacement::Planar {
                    geometry: Region2::Polygon(Polygon2 {
                        outer: vec![
                            [cx - hx, cy - hy],
                            [cx + hx, cy - hy],
                            [cx + hx, cy + hy],
                            [cx - hx, cy + hy],
                        ],
                        holes: Vec::new(),
                    }),
                }
            }
            _ => continue,
        };

        let intent = Intent::CreateOpening {
            id: Some(opening_id.clone()),
            host_id: Some(task.host_entity_id.clone()),
            wall_id: None,
            name: format!("Отверстие под {}", task.mep_entity_id),
            kind: OpeningKind::Void,
            type_id: None,
            placement: Some(placement),
            offset_along_axis: None,
            sill_height: None,
            width: None,
            height: None,
            flip_facing: false,
            flip_hand: false,
            meta: Some(EntityMeta {
                mark: Some("OT-1".to_owned()),
                ..EntityMeta::default()
            }),
        };
        let mut id_gen = UuidIdGenerator::new();
        let tx_id = format!("ot:{}", Uuid::new_v4());
        let compiled = compile_intent(&model, &intent, &tx_id, &mut id_gen)?;
        let next = apply_patch(&model, &compiled.patch).map_err(|e| {
            FactoryApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "PATCH_FAILED",
                e.to_string(),
            )
        })?;
        validate_model(&next).map_err(|errors| FactoryApiError {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            body: crate::error::ApiErrorBody {
                code: "VALIDATION_FAILED".to_owned(),
                message: "Модель не прошла проверку после устройства отверстия".to_owned(),
                errors,
                details: None,
            },
        })?;
        commit_compiled_to_workspace(&state, &branch.workspace_doc_id, &compiled, &actor, None)?;
        model = next;
        applied_pairs.push((task.id.clone(), opening_id));
    }

    let commit = if body.commit && !applied_pairs.is_empty() {
        let mut vcs = state.lock_vcs()?;
        let fresh_branch = vcs.get_branch(&repo_id, &branch.name)?;
        let c = vcs.commit_to_branch(
            &fresh_branch,
            None,
            &model,
            &actor,
            ActorType::Human,
            &format!(
                "feat(openings): устройство {} отверстий по заданиям MR !{}",
                applied_pairs.len(),
                number
            ),
            Some("CreateOpening(Void)"),
        )?;
        for (tid, oid) in &applied_pairs {
            vcs.mark_opening_task_applied(tid, oid)?;
        }
        drop(vcs);
        state.refresh_open_mrs_for_branch(&repo_id, &branch.name)?;
        Some(c)
    } else {
        let mut vcs = state.lock_vcs()?;
        for (tid, oid) in &applied_pairs {
            vcs.mark_opening_task_applied(tid, oid)?;
        }
        None
    };

    let all_tasks = state.lock_vcs()?.list_opening_tasks(&repo_id, number)?;
    Ok(Json(ApplyOpeningTasksResponse {
        applied_count: applied_pairs.len(),
        tasks: all_tasks,
        commit,
    }))
}
