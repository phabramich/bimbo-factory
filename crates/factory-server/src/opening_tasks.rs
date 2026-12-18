use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use bimbo_engine::detect_clashes;
use bimbo_intents::{compile_intent, BatchItem, Intent, UuidIdGenerator};
use bimbo_schema::{
    apply_patch, transform_point3, validate_model, BimboModel, Curve2, Entity, EntityId,
    EntityMeta, ModelIndex, OpeningKind, OpeningPlacement, Polygon2, Profile2, Region2,
};
use factory_vcs::{
    resolve_storey_id, CommitRecord, MergeRequestStatus, OpeningTaskRecord, OpeningTaskStatus,
    VcsError,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::FactoryApiError;
use crate::routes::commit_compiled_to_workspace;
use crate::state::{require_current_review, FactoryState, MrEvalContext};
use factory_vcs::model::OpeningProposal;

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
    if !body.margin_m.is_finite() || !(0.01..=0.5).contains(&body.margin_m) {
        return Err(
            VcsError::InvalidArgument("Clearance must be between 0.01 and 0.5 m.".into()).into(),
        );
    }
    let actor = body.actor.unwrap_or_else(|| "opening-bot".to_owned());
    let (ctx, standards) = review(&state, &slug, number)?;
    let proposals = proposals(&ctx.eval_head_model, standards.clearance_m, body.margin_m);
    let mut vcs = state.lock_vcs()?;
    require_current_review(&vcs, &ctx.mr, &standards)?;
    Ok(Json(vcs.reconcile_opening_tasks(
        &ctx.mr.repo_id,
        number,
        &proposals,
        &actor,
    )?))
}

fn review(
    state: &FactoryState,
    slug: &str,
    number: u64,
) -> Result<(MrEvalContext, factory_vcs::StandardsConfig), FactoryApiError> {
    let repo_id = state.lock_vcs()?.get_repo_by_slug(slug)?.id;
    let ctx = state.resolve_mr_models(&repo_id, number, false)?;
    if ctx.mr.status != MergeRequestStatus::Open {
        return Err(FactoryApiError::new(
            StatusCode::CONFLICT,
            "MR_NOT_OPEN",
            "This merge request is closed.",
        ));
    }
    if !ctx.conflicts.is_empty() || !ctx.merge_validation_errors.is_empty() {
        return Err(VcsError::MergeBlocked("Resolve model conflicts first.".into()).into());
    }
    let standards = state.lock_vcs()?.get_standards(&repo_id)?;
    Ok((ctx, standards))
}

// Only straight runs crossing both host faces can be cut automatically.
// Project the insulated section onto the host mid-plane, including the
// displacement of the run across the thickness of an oblique penetration.
fn proposals(model: &BimboModel, clearance: f64, margin: f64) -> Vec<OpeningProposal> {
    let index = ModelIndex::build(model);
    detect_clashes(model, clearance)
        .into_iter()
        .filter_map(|c| {
            let Entity::MepSegment(seg) = index.get(&c.entity_a)? else {
                return None;
            };
            if seg.mid_point.is_some() {
                return None;
            }
            let host_id = c.entity_b;
            let storey_id = resolve_storey_id(&index, &host_id)?;
            let frame = index.world_placement_of_storey(&storey_id)?;
            let sys = index.mep_system_frame(seg.parent.as_deref()?);
            let local = |node: &str| {
                let Entity::MepNode(n) = index.get(node)? else {
                    return None;
                };
                let p = transform_point3(n.position, &sys);
                let (s, c) = frame.rotation_z.sin_cos();
                let (x, y) = (p[0] - frame.position[0], p[1] - frame.position[1]);
                Some([x * c + y * s, y * c - x * s, p[2] - frame.position[2]])
            };
            let a = local(&seg.start_node_id)?;
            let b = local(&seg.end_node_id)?;
            let thickness = |id: &str| match index.get(id)? {
                Entity::AssemblyType(t) => Some(t.total_thickness()),
                _ => None,
            };
            let (host_kind, thick, da, db, du, dv) = match index.get(&host_id)? {
                Entity::Wall(w) if w.slant_rad == 0. && matches!(w.curve, Curve2::Line { .. }) => {
                    let thick = thickness(&w.type_id)?;
                    let (lo, hi) = w.cross_axis_span(thick);
                    let o = w.curve.start();
                    let u = w.curve.tangent_at_distance(0.);
                    let dist =
                        |p: [f64; 3]| (p[1] - o[1]) * u[0] - (p[0] - o[0]) * u[1] - (lo + hi) * 0.5;
                    (
                        "wall",
                        thick,
                        dist(a),
                        dist(b),
                        (b[0] - a[0]) * u[0] + (b[1] - a[1]) * u[1],
                        b[2] - a[2],
                    )
                }
                Entity::Slab(s) if s.slope.is_none() => {
                    let thick = thickness(&s.type_id)?;
                    let mid = s.elevation_offset - thick * 0.5;
                    (
                        "slab",
                        thick,
                        a[2] - mid,
                        b[2] - mid,
                        b[0] - a[0],
                        b[1] - a[1],
                    )
                }
                _ => return None,
            };
            if da * db >= 0. || da.abs().min(db.abs()) + 1e-6 < thick * 0.5 {
                return None;
            }
            let t = da / (da - db);
            let point = transform_point3(std::array::from_fn(|i| a[i] + t * (b[i] - a[i])), &frame);
            let Entity::ProfileType(profile) = index.get(&seg.type_id)? else {
                return None;
            };
            let radius = match &profile.profile {
                Profile2::Circle { radius } => *radius,
                Profile2::Pipe { outer_diameter, .. } => outer_diameter * 0.5,
                other => {
                    let bb = other.aabb2()?;
                    (bb.max[0] - bb.min[0]).hypot(bb.max[1] - bb.min[1]) * 0.5
                }
            } + seg.insulation_thickness.unwrap_or_default();
            let size = |d: f64| {
                let slope = (d / (db - da)).abs();
                let span = 2. * (radius + clearance).hypot((radius + clearance) * slope)
                    + thick * slope
                    + 2. * margin;
                (span.max(0.15) * 1000.).ceil() / 1000.
            };
            let (width_m, height_m) = (size(du), size(dv));
            if width_m.max(height_m) > 2.4 {
                return None;
            }
            Some(OpeningProposal {
                mep_entity_id: seg.id.clone(),
                host_entity_id: host_id,
                host_kind,
                storey_id: Some(storey_id),
                point,
                width_m,
                height_m,
                margin_m: margin,
            })
        })
        .collect()
}

fn stale() -> FactoryApiError {
    FactoryApiError::new(
        StatusCode::CONFLICT,
        "STALE_OPENING_TASK",
        "The intersection has changed. Sync the branch and regenerate the requests.",
    )
}

pub async fn decide_opening_task(
    State(state): State<FactoryState>,
    Path((slug, number, task_id)): Path<(String, u64, String)>,
    Json(req): Json<DecideOpeningTaskRequest>,
) -> Result<Json<OpeningTaskRecord>, FactoryApiError> {
    let (ctx, standards) = review(&state, &slug, number)?;
    let task = state.lock_vcs()?.get_opening_task(&task_id)?;
    if task.repo_id != ctx.mr.repo_id
        || task.mr_number != number
        || !proposals(&ctx.eval_head_model, standards.clearance_m, task.margin_m)
            .iter()
            .any(|p| p.matches(&task))
    {
        return Err(stale());
    }
    let mut vcs = state.lock_vcs()?;
    require_current_review(&vcs, &ctx.mr, &standards)?;
    let decided_by = req.decided_by.unwrap_or_else(|| "engineer".to_owned());
    let updated = vcs.decide_opening_task(
        &ctx.mr.repo_id,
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

    let (ctx, standards) = review(&state, &slug, number)?;
    let repo_id = &ctx.mr.repo_id;
    let (branch, _) = ctx.branches.as_ref().ok_or_else(stale)?;
    if branch.protected {
        return Err(VcsError::ProtectedBranch(branch.name.clone()).into());
    }
    let model = state.edit_snapshot(branch, true)?;
    let tasks = state.lock_vcs()?.list_opening_tasks(repo_id, number)?;
    let approved: Vec<&OpeningTaskRecord> = tasks
        .iter()
        .filter(|t| t.status == OpeningTaskStatus::Approved)
        .collect();
    if approved.is_empty() {
        return Err(FactoryApiError::new(
            StatusCode::BAD_REQUEST,
            "NO_APPROVED_TASKS",
            "No approved penetration requests to apply.",
        ));
    }

    let margin = approved.first().ok_or_else(stale)?.margin_m;
    let current = proposals(&ctx.eval_head_model, standards.clearance_m, margin);
    let source = proposals(&model, standards.clearance_m, margin);
    let mut applied_pairs: Vec<(String, EntityId)> = Vec::new();
    let mut items = Vec::new();
    let index = ModelIndex::build(&model);
    for task in &approved {
        if !current.iter().any(|p| p.matches(task)) || !source.iter().any(|p| p.matches(task)) {
            return Err(stale());
        }
        let host_ent = model.entities.get(&task.host_entity_id).ok_or_else(stale)?;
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
                let (w, h) = (task.width_m, task.height_m);
                let offset = along - 0.5 * w;
                let sill = task.point[2] - (storey_wp.position[2] + wall.base_offset) - 0.5 * h;
                if offset < 0. || sill < 0. || offset + w > wall_len || sill + h > wall_h {
                    return Err(VcsError::InvalidArgument(
                        "The approved opening does not fit in the wall.".into(),
                    )
                    .into());
                }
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
            _ => return Err(stale()),
        };

        let intent = Intent::CreateOpening {
            id: Some(opening_id.clone()),
            host_id: Some(task.host_entity_id.clone()),
            wall_id: None,
            name: format!("Opening for {}", task.mep_entity_id),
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
        items.push(BatchItem {
            as_ref: None,
            intent: Box::new(intent),
        });
        applied_pairs.push((task.id.clone(), opening_id));
    }

    // One CAS and one undo entry. Check both the workspace and the actual
    // merge candidate before touching either database.
    let mut id_gen = UuidIdGenerator::new();
    let compiled = compile_intent(
        &model,
        &Intent::Batch { items },
        format!("ot:{}", Uuid::new_v4()),
        &mut id_gen,
    )?;
    let simulate = |base: &BimboModel| -> Result<BimboModel, FactoryApiError> {
        let mut patch = compiled.patch.clone();
        patch.base_revision = base.revision;
        let next =
            apply_patch(base, &patch).map_err(|e| VcsError::InvalidArgument(e.to_string()))?;
        validate_model(&next).map_err(VcsError::Validation)?;
        if detect_clashes(&next, standards.clearance_m)
            .iter()
            .any(|c| {
                approved
                    .iter()
                    .any(|t| t.mep_entity_id == c.entity_a && t.host_entity_id == c.entity_b)
            })
        {
            return Err(FactoryApiError::new(
                StatusCode::CONFLICT,
                "OPENING_CLASH_REMAINS",
                "The approved opening leaves a clash. Check its dimensions.",
            ));
        }
        Ok(next)
    };
    let next = simulate(&model)?;
    simulate(&ctx.eval_head_model)?;
    let commit = {
        let mut vcs = state.lock_vcs()?;
        require_current_review(&vcs, &ctx.mr, &standards)?;
        if vcs.list_opening_tasks(repo_id, number)? != tasks {
            return Err(stale());
        }
        commit_compiled_to_workspace(&state, &branch.workspace_doc_id, &compiled, &actor, None)?;
        if body.commit {
            Some(vcs.commit_openings(branch, &next, &actor, number, &applied_pairs)?)
        } else {
            vcs.mark_openings_applied(&applied_pairs)?;
            None
        }
    };
    if commit.is_some() {
        state.refresh_open_mrs_for_branch(repo_id, &branch.name)?;
    }
    let tasks = state.lock_vcs()?.list_opening_tasks(repo_id, number)?;
    Ok(Json(ApplyOpeningTasksResponse {
        applied_count: applied_pairs.len(),
        tasks,
        commit,
    }))
}
