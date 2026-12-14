//! Disposable, read-only design views. Both Studio and Factory use these
//! functions on immutable snapshots. No derived graph is persisted.
use crate::{BimEngine, EngineError};
use bimbo_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

mod compare;
mod impact;
mod plan;
mod schedules;
pub use impact::impact;
use plan::Plans;
pub use schedules::{
    filter_schedule_rows, schedule_csv, schedule_rows, ScheduleFilter, ScheduleRow,
};

fn invalid(s: &str) -> EngineError {
    EngineError::InvalidArgument(s.to_owned())
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DesignQuery {
    pub action: Action,
    pub base_revision: Option<u64>,
    pub revision: Option<u64>,
    pub from: String,
    pub to: String,
    pub entity: String,
    pub layer: String,
    pub phase_id: Option<String>,
    pub tolerance_mm: Option<f64>,
    pub schedule_group: Option<String>,
    pub schedule_level: Option<String>,
    pub schedule_search: Option<String>,
    pub grouped: bool,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    #[default]
    Levels,
    Impact,
    Compare,
    Rank,
    Vertical,
    Schedules,
    Norms,
}

/// Retrieve either or both sides of a comparison from one continuous log tail.
pub fn query_document(
    engine: &BimEngine,
    doc: &str,
    q: &DesignQuery,
) -> Result<Value, EngineError> {
    query_document_with_norms(engine, doc, q, &crate::NormsConfig::default())
}

pub fn query_document_with_norms(
    engine: &BimEngine,
    doc: &str,
    q: &DesignQuery,
    config: &crate::NormsConfig,
) -> Result<Value, EngineError> {
    let Some(since) = q.base_revision.into_iter().chain(q.revision).min() else {
        return analyze_with_norms(None, &engine.get_snapshot(doc)?, q, config);
    };
    let (mut cursor, records) = engine.snapshot_with_revision_log_since(doc, since)?;
    let target = q.revision.unwrap_or(cursor.revision);
    if target > cursor.revision
        || q.base_revision.is_some_and(|b| b > cursor.revision)
        || cursor.revision - since != records.len() as u64
    {
        return Err(invalid(
            "Requested revision unavailable or history incomplete",
        ));
    }
    let mut before = None;
    let mut after = None;
    for rec in records.into_iter().rev() {
        if cursor.revision == target {
            after = Some(cursor.clone())
        }
        if Some(cursor.revision) == q.base_revision {
            before = Some(cursor.clone())
        }
        if rec.revision != cursor.revision {
            return Err(invalid("Incomplete revision history"));
        }
        let mut inverse = rec.inverse_patch;
        inverse.base_revision = cursor.revision;
        cursor = apply_patch(&cursor, &inverse).map_err(|e| EngineError::Storage(e.to_string()))?;
        cursor.revision = rec.revision - 1;
    }
    if q.base_revision == Some(since) {
        before = Some(cursor.clone())
    }
    analyze_with_norms(
        before.as_ref(),
        after.as_ref().unwrap_or(&cursor),
        q,
        config,
    )
}

fn levels(model: &BimboModel) -> Vec<Value> {
    let index = ModelIndex::build(model);
    let mut levels: Vec<_> = index
        .entities_of_type(EntityType::Storey)
        .iter()
        .map(|s| {
            let z = index.world_z_of_storey(s.id()).unwrap_or_default();
            let parent = s.parent().and_then(|p| index.get(p)).map(Entity::name);
            (
                z,
                json!({"id":s.id(),"name":s.name(),"z":z,"parent":parent}),
            )
        })
        .collect();
    levels.sort_by(|a, b| a.0.total_cmp(&b.0));
    levels.into_iter().map(|(_, l)| l).collect()
}

pub fn analyze(
    base: Option<&BimboModel>,
    head: &BimboModel,
    q: &DesignQuery,
) -> Result<Value, EngineError> {
    analyze_with_norms(base, head, q, &crate::NormsConfig::default())
}

pub fn analyze_with_norms(
    base: Option<&BimboModel>,
    head: &BimboModel,
    q: &DesignQuery,
    config: &crate::NormsConfig,
) -> Result<Value, EngineError> {
    let prior = base.unwrap_or(head);
    let mm = q.tolerance_mm.unwrap_or(5.);
    if !(0. ..=250.).contains(&mm) {
        return Err(invalid("Tolerance must be 0–250 mm"));
    }
    if let Some(p) = &q.phase_id {
        for model in [prior, head] {
            if !matches!(
                model.entities.get(p).map(AsRef::as_ref),
                Some(Entity::Phase(_))
            ) {
                return Err(invalid("Unknown phase"));
            }
        }
    }
    match q.action {
        Action::Levels => Ok(
            json!({"base":levels(prior),"head":levels(head),"baseRevision":prior.revision,"revision":head.revision,
            "phases":head.entities.values().filter_map(|e|match e.as_ref(){Entity::Phase(p) if prior.entities.contains_key(&p.id)=>Some(json!({"id":p.id,"name":p.name})),_=>None}).collect::<Vec<_>>()}),
        ),
        Action::Impact => {
            let old = base
                .filter(|m| m.entities.contains_key(&q.entity))
                .map(|m| impact(m, &q.entity))
                .transpose()?;
            let new = if head.entities.contains_key(&q.entity) {
                Some(impact(head, &q.entity)?)
            } else {
                None
            };
            if old.is_none() && new.is_none() {
                return Err(invalid("Unknown entity"));
            }
            Ok(json!({"before":old,"after":new}))
        }
        Action::Schedules => {
            let raw = schedule_rows(head, q.phase_id.as_deref());
            let has_filter = q.schedule_group.is_some()
                || q.schedule_level.is_some()
                || q.schedule_search.is_some()
                || q.grouped
                || q.offset.is_some()
                || q.limit.is_some();
            if !has_filter {
                return Ok(json!({"total": raw.len(), "rows": raw}));
            }
            let filter = ScheduleFilter {
                group: q.schedule_group.clone(),
                level: q.schedule_level.clone(),
                search: q.schedule_search.clone(),
                grouped: q.grouped,
                offset: q.offset,
                limit: q.limit,
            };
            let (rows, total) = filter_schedule_rows(raw, &filter);
            Ok(json!({"total": total, "rows": rows}))
        }
        Action::Norms => {
            let report = crate::norms::evaluate_norms(head, config);
            serde_json::to_value(&report).map_err(|e| EngineError::Storage(e.to_string()))
        }
        _ => {
            let plans = Plans::new(head, q);
            let tol = mm / 1000. + 1e-9;
            if q.action == Action::Vertical {
                return Ok(compare::vertical(&plans, tol));
            }
            let prior_plans = base.map(|m| Plans::new(m, q));
            let before = prior_plans.as_ref().unwrap_or(&plans);
            let left = before
                .floors
                .get(&q.from)
                .ok_or_else(|| invalid("Unknown reference level"))?;
            if q.action == Action::Rank {
                let mut ranks = Vec::new();
                for (id, right) in &plans.floors {
                    if id == &q.from && base.is_none() {
                        continue;
                    }
                    let rows = compare::pairs(left, right, tol, id == &q.from);
                    let same = rows.iter().filter(|r| r.status == "same").count();
                    let n = left.len() + right.len();
                    ranks.push(
                        json!({"id":id,"same":same,"left":left.len(),"right":right.len(),
                        "score":if n==0{None}else{Some(2.*same as f64/n as f64)}}),
                    );
                }
                return Ok(json!({"ranks":ranks}));
            }
            let right = plans
                .floors
                .get(&q.to)
                .ok_or_else(|| invalid("Unknown comparison level"))?;
            Ok(
                json!({"left":left,"right":right,"pairs":compare::pairs(left,right,tol,q.from==q.to)}),
            )
        }
    }
}
