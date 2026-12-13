use std::collections::BTreeMap;

use bimbo_engine::{compute_quantities, coordination_report};
use bimbo_schema::{BimboModel, SpaceFunction, ZoneKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricDelta {
    pub base: f64,
    pub head: f64,
    pub delta: f64,
}

impl MetricDelta {
    pub fn from_pair(base: f64, head: f64) -> Self {
        Self {
            base: round3(base),
            head: round3(head),
            delta: round3(head - base),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CountDelta {
    pub base: usize,
    pub head: usize,
    pub delta: i64,
}

impl CountDelta {
    pub fn from_pair(base: usize, head: usize) -> Self {
        let b = i64::try_from(base).unwrap_or(i64::MAX);
        let h = i64::try_from(head).unwrap_or(i64::MAX);
        Self {
            base,
            head,
            delta: h - b,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaCoverage {
    pub explicit_m2: MetricDelta,
    pub inferred_m2: MetricDelta,
    pub unclassified_m2: MetricDelta,
    pub conflicting_m2: MetricDelta,
    pub commercial_m2: MetricDelta,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TepDiff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_coverage: Option<AreaCoverage>,
    pub gross_floor_area_m2: MetricDelta,
    pub total_space_area_m2: MetricDelta,
    pub residential_area_m2: MetricDelta,
    pub common_area_m2: MetricDelta,
    pub efficiency_k1: MetricDelta,
    pub area_by_function: BTreeMap<String, MetricDelta>,
    pub rebar_mass_kg: MetricDelta,
    pub mep_total_length_m: MetricDelta,
    pub room_count: CountDelta,
    pub entity_count: CountDelta,
    pub entity_counts_by_type: BTreeMap<String, CountDelta>,
}

fn round3(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 1000.0).round() / 1000.0
}

fn function_key(func: SpaceFunction) -> String {
    serde_json::to_value(func)
        .ok()
        .and_then(|v| v.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "other".to_owned())
}

fn is_residential(func: SpaceFunction) -> bool {
    matches!(
        func,
        SpaceFunction::Living
            | SpaceFunction::Kitchen
            | SpaceFunction::Bedroom
            | SpaceFunction::Bathroom
    )
}

fn is_common(func: SpaceFunction) -> bool {
    matches!(
        func,
        SpaceFunction::Corridor
            | SpaceFunction::Lobby
            | SpaceFunction::Stairwell
            | SpaceFunction::Elevator
    )
}

#[derive(Default)]
struct Coverage {
    explicit: f64,
    inferred: f64,
    unknown: f64,
    conflicting: f64,
    commercial: f64,
}

struct SnapshotTep {
    coverage: Coverage,
    gross_floor_area_m2: f64,
    total_space_area_m2: f64,
    residential_area_m2: f64,
    common_area_m2: f64,
    efficiency_k1: f64,
    area_by_function: BTreeMap<String, f64>,
    rebar_mass_kg: f64,
    mep_total_length_m: f64,
    room_count: usize,
    entity_count: usize,
    entity_counts_by_type: BTreeMap<String, usize>,
}

fn compute_snapshot_tep(doc_id: &str, model: &BimboModel) -> SnapshotTep {
    let quantities = compute_quantities(doc_id, model, None);
    let coord = coordination_report(model, None).ok();

    let mut area_by_function: BTreeMap<String, f64> = BTreeMap::new();
    let mut coverage = Coverage::default();
    let mut residential = 0.0;
    let mut common = 0.0;
    let mut room_count = 0usize;
    let mut mep_total_length_m = 0.0;

    if let Some(report) = coord {
        room_count = report.rooms.len();
        for room in &report.rooms {
            let key = function_key(room.function);
            *area_by_function.entry(key).or_insert(0.0) += room.area_m2;
            // Functional and technical zones overlap. Count each space once.
            let mut uses = room.zones.iter().filter(|z| {
                matches!(
                    z.kind,
                    ZoneKind::Apartment
                        | ZoneKind::CommonArea
                        | ZoneKind::CommercialUnit
                        | ZoneKind::Tenancy
                )
            });
            let usage = uses.next().map(|z| z.kind);
            let area = room.area_m2;
            if uses.next().is_some() {
                coverage.conflicting += area;
                continue;
            }
            match usage {
                Some(ZoneKind::Apartment) => {
                    residential += area;
                    coverage.explicit += area
                }
                Some(ZoneKind::CommonArea) => {
                    common += area;
                    coverage.explicit += area
                }
                Some(ZoneKind::CommercialUnit) => {
                    coverage.commercial += area;
                    coverage.explicit += area
                }
                None if is_residential(room.function) => {
                    residential += area;
                    coverage.inferred += area
                }
                None if is_common(room.function) => {
                    common += area;
                    coverage.inferred += area
                }
                _ => coverage.unknown += area,
            }
        }
        for sys in &report.systems {
            mep_total_length_m += sys.length_m;
        }
    }

    let k1 = if quantities.total_gross_floor_area_m2 > 1e-6 {
        residential / quantities.total_gross_floor_area_m2
    } else {
        0.0
    };

    let mut entity_counts_by_type = BTreeMap::new();
    for (ty, count) in &quantities.entity_counts {
        let key = serde_json::to_value(ty)
            .ok()
            .and_then(|v| v.as_str().map(ToOwned::to_owned))
            .unwrap_or_else(|| format!("{ty:?}"));
        entity_counts_by_type.insert(key, *count);
    }

    SnapshotTep {
        coverage,
        gross_floor_area_m2: quantities.total_gross_floor_area_m2,
        total_space_area_m2: quantities.total_space_area_m2,
        residential_area_m2: residential,
        common_area_m2: common,
        efficiency_k1: k1,
        area_by_function,
        rebar_mass_kg: quantities.rebar_mass_kg,
        mep_total_length_m,
        room_count,
        entity_count: model.entities.len(),
        entity_counts_by_type,
    }
}

pub fn compute_tep_diff(base: &BimboModel, head: &BimboModel) -> TepDiff {
    let b = compute_snapshot_tep("base", base);
    let h = compute_snapshot_tep("head", head);

    let mut all_funcs: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for (k, v) in b.area_by_function {
        all_funcs.entry(k).or_insert((0.0, 0.0)).0 = v;
    }
    for (k, v) in h.area_by_function {
        all_funcs.entry(k).or_insert((0.0, 0.0)).1 = v;
    }
    let area_by_function = all_funcs
        .into_iter()
        .map(|(k, (bv, hv))| (k, MetricDelta::from_pair(bv, hv)))
        .collect();

    let mut all_types: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (k, v) in b.entity_counts_by_type {
        all_types.entry(k).or_insert((0, 0)).0 = v;
    }
    for (k, v) in h.entity_counts_by_type {
        all_types.entry(k).or_insert((0, 0)).1 = v;
    }
    let entity_counts_by_type = all_types
        .into_iter()
        .map(|(k, (bc, hc))| (k, CountDelta::from_pair(bc, hc)))
        .collect();

    TepDiff {
        area_coverage: Some(AreaCoverage {
            explicit_m2: MetricDelta::from_pair(b.coverage.explicit, h.coverage.explicit),
            inferred_m2: MetricDelta::from_pair(b.coverage.inferred, h.coverage.inferred),
            unclassified_m2: MetricDelta::from_pair(b.coverage.unknown, h.coverage.unknown),
            conflicting_m2: MetricDelta::from_pair(b.coverage.conflicting, h.coverage.conflicting),
            commercial_m2: MetricDelta::from_pair(b.coverage.commercial, h.coverage.commercial),
        }),
        gross_floor_area_m2: MetricDelta::from_pair(b.gross_floor_area_m2, h.gross_floor_area_m2),
        total_space_area_m2: MetricDelta::from_pair(b.total_space_area_m2, h.total_space_area_m2),
        residential_area_m2: MetricDelta::from_pair(b.residential_area_m2, h.residential_area_m2),
        common_area_m2: MetricDelta::from_pair(b.common_area_m2, h.common_area_m2),
        efficiency_k1: MetricDelta::from_pair(b.efficiency_k1, h.efficiency_k1),
        area_by_function,
        rebar_mass_kg: MetricDelta::from_pair(b.rebar_mass_kg, h.rebar_mass_kg),
        mep_total_length_m: MetricDelta::from_pair(b.mep_total_length_m, h.mep_total_length_m),
        room_count: CountDelta::from_pair(b.room_count, h.room_count),
        entity_count: CountDelta::from_pair(b.entity_count, h.entity_count),
        entity_counts_by_type,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn corridor_usage_respects_overlays_conflicts_and_missing_zones() {
        let mut m = BimboModel::empty_site("site", "S");
        for e in [
            json!({"type":"Building","id":"b","name":"B","parent":"site","placement":{"position":[0,0,0],"rotationZ":0}}),
            json!({"type":"Storey","id":"f","parent":"b","name":"1","elevation":0,"height":3}),
            json!({"type":"Space","id":"s","parent":"f","name":"Hall","function":"corridor","geometry":{"kind":"polygon","outer":[[0,0],[2,0],[2,3],[0,3]]},"baseOffset":0,"height":3}),
        ] {
            m.entities.insert(
                e["id"].as_str().unwrap().into(),
                serde_json::from_value(e).unwrap(),
            );
        }
        let mut zoned = m.clone();
        for (id, kind) in [("a", "apartment"), ("h", "hvacZone")] {
            zoned.entities.insert(id.into(),serde_json::from_value(json!({"type":"Zone","id":id,"name":id,"parent":"b","kind":kind,"spaceIds":["s"]})).unwrap());
        }
        bimbo_schema::validate_model(&zoned).unwrap();
        let delta = compute_tep_diff(&m, &zoned);
        assert_eq!(delta.common_area_m2.delta, -6.);
        assert_eq!(delta.residential_area_m2.delta, 6.);
        assert_eq!(delta.area_coverage.unwrap().explicit_m2.head, 6.);
        zoned.entities.insert("common".into(), serde_json::from_value(json!({"type":"Zone","id":"common","name":"Common","parent":"b","kind":"commonArea","spaceIds":["s"]})).unwrap());
        let delta = compute_tep_diff(&m, &zoned);
        assert_eq!(delta.residential_area_m2.head, 0.);
        assert_eq!(delta.common_area_m2.head, 0.);
        assert_eq!(delta.area_coverage.unwrap().conflicting_m2.head, 6.);
    }
}
