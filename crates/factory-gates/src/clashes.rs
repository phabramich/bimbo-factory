use std::collections::BTreeMap;

use bimbo_engine::{detect_clashes, ClashKind, ClashReport};
use bimbo_schema::BimboModel;
use factory_vcs::StandardsConfig;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeltaClashReport {
    pub new_clashes: Vec<ClashReport>,
    pub resolved_clashes: Vec<ClashReport>,
    pub existing_clashes: Vec<ClashReport>,
    #[serde(default)]
    pub worsened_clashes: Vec<ClashReport>,
    pub base_total: usize,
    pub head_total: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClashPairKey {
    pub kind: ClashKind,
    pub a: String,
    pub b: String,
}

pub fn clash_key(clash: &ClashReport) -> ClashPairKey {
    let (a, b) = if clash.entity_a <= clash.entity_b {
        (clash.entity_a.clone(), clash.entity_b.clone())
    } else {
        (clash.entity_b.clone(), clash.entity_a.clone())
    };
    ClashPairKey {
        kind: clash.kind,
        a,
        b,
    }
}

fn is_clash_waived(clash: &ClashReport, config: &StandardsConfig) -> bool {
    let code = format!("CLASH_{:?}", clash.kind);
    let now = factory_vcs::store::now_ms();
    config.waivers.iter().any(|w| {
        w.expires_at_ms.is_none_or(|exp| exp > now)
            && w.rule_code == code
            && w.entity_id
                .as_deref()
                .is_none_or(|id| id == clash.entity_a || id == clash.entity_b)
    })
}

pub fn compute_delta_clashes(base: &BimboModel, head: &BimboModel) -> DeltaClashReport {
    compute_delta_clashes_with_config(base, head, &StandardsConfig::default())
}

pub fn compute_delta_clashes_with_config(
    base: &BimboModel,
    head: &BimboModel,
    config: &StandardsConfig,
) -> DeltaClashReport {
    let clr = config.clearance_m.max(0.0);
    let base_list = detect_clashes(base, clr);
    let head_list = detect_clashes(head, clr);

    let mut base_map: BTreeMap<ClashPairKey, ClashReport> = BTreeMap::new();
    for c in &base_list {
        if !is_clash_waived(c, config) {
            base_map.insert(clash_key(c), c.clone());
        }
    }

    let mut head_map: BTreeMap<ClashPairKey, ClashReport> = BTreeMap::new();
    for c in &head_list {
        if !is_clash_waived(c, config) {
            head_map.insert(clash_key(c), c.clone());
        }
    }

    let mut new_clashes = Vec::new();
    let mut existing_clashes = Vec::new();
    let mut resolved_clashes = Vec::new();
    let mut worsened_clashes = Vec::new();
    let worsening_thresh = config.worsening_clash_threshold_m.max(0.0);

    for (key, c) in &head_map {
        if let Some(prev) = base_map.get(key) {
            existing_clashes.push(c.clone());
            if worsening_thresh > 0.0 && c.penetration_m >= prev.penetration_m + worsening_thresh {
                worsened_clashes.push(c.clone());
            }
        } else {
            new_clashes.push(c.clone());
        }
    }

    for (key, c) in &base_map {
        if !head_map.contains_key(key) {
            resolved_clashes.push(c.clone());
        }
    }

    DeltaClashReport {
        new_clashes,
        resolved_clashes,
        existing_clashes,
        worsened_clashes,
        base_total: base_list.len(),
        head_total: head_list.len(),
    }
}
