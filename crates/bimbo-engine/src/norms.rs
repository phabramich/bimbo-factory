//! Pure-Rust developer engineering norms checks:
//! - Insolation (ГОСТ Р 57795-2017 / СанПиН 1.2.3685-21)
//! - Daylight factor КЕО (СП 52.13330.2016)
//! - Fire safety & egress (СП 1.13130.2020)
//! - Parking clearance, ramps & stalls (СП 113.13330.2023)

use std::fmt::Write as _;

use bimbo_schema::{BimboModel, EntityId, ModelIndex, Point3};
use serde::{Deserialize, Serialize};

pub mod fire;
pub mod insolation;
pub mod keo;
pub mod parking;
pub mod raycast;

pub use fire::{corridor_clear_width_m, evaluate_fire, FireConfig, FireFinding, FireReport};
pub use insolation::{
    evaluate_insolation, ApartmentInsolationResult, ClimateZone, InsolationConfig,
    InsolationReport, RoomInsolationResult, WindowInsolationResult,
};
pub use keo::{evaluate_keo, KeoConfig, KeoReport, SpaceKeoResult};
pub use parking::{evaluate_parking, ParkingConfig, ParkingFinding, ParkingReport};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NormStatus {
    NotApplicable,
    Pass,
    InsufficientData,
    Warn,
    Fail,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NormsConfig {
    pub insolation: InsolationConfig,
    pub keo: KeoConfig,
    pub fire: FireConfig,
    pub parking: ParkingConfig,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormFindingItem {
    pub domain: String,
    pub rule_code: String,
    pub severity: NormStatus,
    pub title: String,
    pub message: String,
    pub entity_ids: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<Point3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NormsReport {
    pub overall_status: NormStatus,
    #[serde(default)]
    pub config: NormsConfig,
    #[serde(default)]
    pub method_version: u32,
    pub insolation: InsolationReport,
    pub keo: KeoReport,
    pub fire: FireReport,
    pub parking: ParkingReport,
    pub findings: Vec<NormFindingItem>,
    pub triangle_count: usize,
}

pub fn evaluate_norms(model: &BimboModel, config: &NormsConfig) -> NormsReport {
    let index = ModelIndex::build(model);
    let bvh = raycast::build_occluder_bvh(model, &index);
    let insolation = evaluate_insolation(model, &index, &bvh, &config.insolation);
    let keo = evaluate_keo(model, &index, &bvh, &config.keo);
    let fire = evaluate_fire(model, &index, &config.fire);
    let parking = evaluate_parking(model, &index, &config.parking);

    let mut findings = Vec::new();
    // Window measurements are evidence. The decision applies to a whole
    // apartment, or to an individual habitable room outside an apartment.
    let provisional = insolation.world_source == "defaultMoscow";
    let insolation_severity = if provisional {
        NormStatus::Warn
    } else {
        NormStatus::Fail
    };
    if provisional && insolation.status != NormStatus::NotApplicable {
        findings.push(NormFindingItem {
            domain: "insolation".into(),
            rule_code: "INSOLATION_LOCATION".into(),
            severity: NormStatus::Warn,
            title: "Не заданы координаты участка".into(),
            message: "Расчёт предварительный. Уточните координаты участка и направление на север."
                .into(),
            entity_ids: model.roots.clone(),
            storey_id: None,
            point: None,
            measured: None,
            limit: None,
        });
    }
    for a in insolation
        .apartments
        .iter()
        .filter(|a| a.status == NormStatus::Fail)
    {
        findings.push(NormFindingItem {
            domain: "insolation".into(),
            rule_code: "NORM_INSOLATION".into(),
            severity: insolation_severity,
            title: format!("Недостаточная инсоляция квартиры «{}»", a.name),
            message: format!(
                "Комнат с достаточной инсоляцией {} из {}, требуется {}.",
                a.passing_room_count, a.habitable_room_count, a.required_passing_rooms
            ),
            entity_ids: vec![a.zone_id.clone()],
            storey_id: None,
            point: None,
            measured: Some(a.passing_room_count as f64),
            limit: Some(a.required_passing_rooms as f64),
        });
    }
    let windows: std::collections::BTreeMap<_, _> = insolation
        .windows
        .iter()
        .map(|w| (&w.opening_id, w))
        .collect();
    for r in insolation
        .rooms
        .iter()
        .filter(|r| r.habitable && !r.in_apartment && r.status == NormStatus::Fail)
    {
        let best = r
            .window_ids
            .iter()
            .filter_map(|id| windows.get(id))
            .max_by_key(|w| w.max_continuous_minutes);
        let message = if best.is_none() {
            "Не найдено связанных окон.".into()
        } else {
            format!(
                "Лучшее непрерывное освещение {} мин, требуется {} мин. Максимум за день {} мин.",
                r.best_continuous_minutes,
                insolation.required_continuous_minutes,
                r.best_total_minutes
            )
        };
        findings.push(NormFindingItem {
            domain: "insolation".into(),
            rule_code: "NORM_INSOLATION".into(),
            severity: insolation_severity,
            title: format!("Недостаточная инсоляция помещения «{}»", r.space_name),
            message,
            entity_ids: vec![r.space_id.clone()],
            storey_id: r.storey_id.clone(),
            point: best.map(|w| w.point),
            measured: Some(f64::from(r.best_continuous_minutes)),
            limit: Some(f64::from(insolation.required_continuous_minutes)),
        });
    }

    for sp in &keo.spaces {
        if sp.status == NormStatus::Fail {
            findings.push(NormFindingItem {
                domain: "keo".to_owned(),
                rule_code: "NORM_KEO".to_owned(),
                severity: NormStatus::Fail,
                title: format!("Низкий КЕО в «{}»", sp.space_name),
                message: format!(
                    "Расчётный КЕО {:.2}% (прямая неба {:.2}% + отражённая {:.2}%) ниже минимума {:.2}% (СП 52.13330).",
                    sp.keo_pct, sp.sky_component_pct, sp.irc_pct, sp.min_required_pct
                ),
                entity_ids: vec![sp.space_id.clone()],
                storey_id: sp.storey_id.clone(),
                point: Some(sp.calc_point),
                measured: Some(sp.keo_pct),
                limit: Some(sp.min_required_pct),
            });
        }
    }

    for f in &fire.findings {
        findings.push(NormFindingItem {
            domain: "fire".to_owned(),
            rule_code: f.rule_code.clone(),
            severity: f.severity,
            title: f.title.clone(),
            message: f.message.clone(),
            entity_ids: f.entity_ids.clone(),
            storey_id: f.storey_id.clone(),
            point: f.point,
            measured: f.measured,
            limit: f.limit,
        });
    }

    for p in &parking.findings {
        findings.push(NormFindingItem {
            domain: "parking".to_owned(),
            rule_code: p.rule_code.clone(),
            severity: p.severity,
            title: p.title.clone(),
            message: p.message.clone(),
            entity_ids: p.entity_ids.clone(),
            storey_id: p.storey_id.clone(),
            point: p.point,
            measured: p.measured,
            limit: p.limit,
        });
    }

    let overall_status = [insolation.status, keo.status, fire.status, parking.status]
        .into_iter()
        .max()
        .unwrap_or(NormStatus::Pass);

    NormsReport {
        overall_status,
        config: config.clone(),
        method_version: 2,
        insolation,
        keo,
        fire,
        parking,
        findings,
        triangle_count: bvh.triangle_count(),
    }
}

pub fn norms_summary_csv(report: &NormsReport) -> String {
    let mut out =
        String::from("\u{feff}Domain;Rule;Status;Title;Measured;Limit;Entities;Message\r\n");
    let q = |s: &str| {
        let p = if s.trim_start().starts_with(['=', '+', '-', '@'])
            || s.starts_with(['\r', '\n', '\t'])
        {
            "'"
        } else {
            ""
        };
        format!("\"{p}{}\"", s.replace('"', "\"\""))
    };
    for f in &report.findings {
        let status = match f.severity {
            NormStatus::NotApplicable => "NOT_APPLICABLE",
            NormStatus::InsufficientData => "INSUFFICIENT_DATA",
            NormStatus::Pass => "PASS",
            NormStatus::Warn => "WARN",
            NormStatus::Fail => "FAIL",
        };
        let m = f.measured.map(|v| format!("{v:.3}")).unwrap_or_default();
        let l = f.limit.map(|v| format!("{v:.3}")).unwrap_or_default();
        let ids = f.entity_ids.join(", ");
        let _ = writeln!(
            out,
            "{};{};{};{};{};{};{};{}\r",
            q(&f.domain),
            q(&f.rule_code),
            q(status),
            q(&f.title),
            q(&m),
            q(&l),
            q(&ids),
            q(&f.message)
        );
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use bimbo_schema::{
        AssemblyTypeEntity, AssemblyUsage, BuildingEntity, BuildingKind, Curve2, Curve3, Entity,
        EntityMeta, JoinPolicy, LayerRole, MassEntity, MassForm, MassOperation, MassUsage,
        MaterialCategory, MaterialEntity, MaterialLayer, MemberEntity, MemberRole, OpeningEntity,
        OpeningKind, OpeningOperation, OpeningPlacement, OpeningTypeEntity, Placement2, Polygon2,
        Profile2, ProfileTypeEntity, ProfileUsage, RampEntity, RampPart, Region2, SpaceEntity,
        SpaceFunction, StairConstruction, StairTypeEntity, StoreyEntity, StoreyKind, VerticalSpan,
        WallAlignment, WallEntity, WorldPlacement,
    };
    use std::sync::Arc;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
        Region2::Polygon(Polygon2 {
            outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            holes: Vec::new(),
        })
    }

    fn base_norm_model() -> BimboModel {
        let mut m = BimboModel::empty_site("site:1", "Site");
        let entities = vec![
            Entity::Site(bimbo_schema::SiteEntity {
                id: "site:1".into(),
                name: "Moscow Site".into(),
                parent: None,
                meta: EntityMeta::default(),
                world: Some(WorldPlacement {
                    latitude: 55.7558,
                    longitude: 37.6173,
                    elevation: 0.0,
                    true_north_rad: 0.0,
                }),
                boundary: None,
            }),
            Entity::Material(MaterialEntity {
                id: "mat:c".into(),
                name: "Concrete".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Concrete,
                color: "#CCCCCC".into(),
                opacity: 1.0,
                density_kg_m3: None,
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            }),
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:w".into(),
                name: "W250".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Wall,
                layers: vec![MaterialLayer {
                    material_id: "mat:c".into(),
                    thickness: 0.25,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
            Entity::OpeningType(OpeningTypeEntity {
                id: "ot:win".into(),
                name: "Win".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Window,
                default_width: 2.0,
                default_height: 1.8,
                default_sill: 0.8,
                operation: OpeningOperation::TiltTurn,
                frame_material_id: None,
                panel_material_id: None,
                family_type_id: None,
                fire_rating: None,
                u_value_wm2k: None,
                acoustic_rw_db: None,
            }),
            Entity::Building(BuildingEntity {
                id: "b:1".into(),
                name: "B1".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                placement: Placement2::default(),
                kind: BuildingKind::Residential,
            }),
            Entity::Storey(StoreyEntity {
                id: "st:1".into(),
                name: "L1".into(),
                parent: Some("b:1".into()),
                meta: EntityMeta::default(),
                elevation: 0.0,
                height: 3.0,
                kind: StoreyKind::Ground,
            }),
            // South wall + window (passes insolation & KEO)
            Entity::Wall(WallEntity {
                id: "wall:s".into(),
                name: "South".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [6.0, 0.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Opening(OpeningEntity {
                id: "open:south".into(),
                name: "Win S".into(),
                parent: Some("wall:s".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Window,
                type_id: Some("ot:win".into()),
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 2.0,
                    sill_height: 0.8,
                    width: 2.0,
                    height: 1.8,
                },
                flip_facing: false,
                flip_hand: false,
            }),
            // North wall + window (fails insolation)
            Entity::Wall(WallEntity {
                id: "wall:n".into(),
                name: "North".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([6.0, 8.0], [0.0, 8.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            }),
            Entity::Opening(OpeningEntity {
                id: "open:north".into(),
                name: "Win N".into(),
                parent: Some("wall:n".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Window,
                type_id: Some("ot:win".into()),
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 2.0,
                    sill_height: 0.8,
                    width: 2.0,
                    height: 1.8,
                },
                flip_facing: false,
                flip_hand: false,
            }),
            Entity::Space(SpaceEntity {
                id: "sp:south".into(),
                name: "South Living".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                function: SpaceFunction::Living,
                number: Some("101".into()),
                geometry: rect(0.2, 0.2, 5.8, 3.8),
                base_offset: 0.0,
                height: 2.8,
                unheated: false,
                boundary_walls: Vec::new(),
            }),
            Entity::Space(SpaceEntity {
                id: "sp:north".into(),
                name: "North Bedroom".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                function: SpaceFunction::Bedroom,
                number: Some("102".into()),
                geometry: rect(0.2, 4.2, 5.8, 7.8),
                base_offset: 0.0,
                height: 2.8,
                unheated: false,
                boundary_walls: Vec::new(),
            }),
        ];
        for e in entities {
            m.entities.insert(e.id().to_owned(), Arc::new(e));
        }
        m
    }

    #[test]
    fn occluder_is_the_nearest_surface_even_when_the_far_branch_is_visited_first() {
        let triangles = (1..=16)
            .map(|i| {
                let z = i as f64;
                raycast::Triangle {
                    v0: [0., 0., z],
                    v1: [1., 0., z],
                    v2: [0., 1., z],
                    entity_id: format!("face:{i}"),
                }
            })
            .collect();
        let bvh = raycast::TriangleBvh::build(triangles);
        let hit = |x, ignore| bvh.any_hit([x, 0.25, 17.], [0., 0., -1.], 0., 20., ignore);
        assert_eq!(hit(0.25, None).as_deref(), Some("face:16"));
        assert_eq!(hit(0., Some("face:16")).as_deref(), Some("face:15"));
        assert_eq!(hit(-0.1, None), None);
    }

    #[test]
    fn slab_rays_cross_the_void_but_hit_the_inner_island_and_surrounding_floor() {
        let mut m = base_norm_model();
        let entities = [
            Entity::AssemblyType(AssemblyTypeEntity {
                id: "asm:s".into(),
                name: "Floor".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: AssemblyUsage::Slab,
                layers: vec![MaterialLayer {
                    material_id: "mat:c".into(),
                    thickness: 0.25,
                    role: LayerRole::Structure,
                }],
                fire_rating: None,
                acoustic_rw_db: None,
            }),
            Entity::Slab(bimbo_schema::SlabEntity {
                id: "slab:1".into(),
                name: "Floor".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:s".into(),
                kind: bimbo_schema::SlabKind::Floor,
                geometry: rect(0., 0., 6., 8.),
                elevation_offset: 1.6,
                slope: None,
                structural: true,
            }),
            Entity::Opening(OpeningEntity {
                id: "open:slab".into(),
                name: "Void".into(),
                parent: Some("slab:1".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Void,
                type_id: None,
                flip_facing: false,
                flip_hand: false,
                placement: OpeningPlacement::Planar {
                    geometry: Region2::polygon(
                        vec![[1., 1.], [5., 1.], [5., 5.], [1., 5.]],
                        vec![vec![[2., 2.], [2., 4.], [4., 4.], [4., 2.]]],
                    ),
                },
            }),
        ];
        for e in entities {
            m.entities.insert(e.id().into(), Arc::new(e));
        }
        let bvh = raycast::build_occluder_bvh(&m, &ModelIndex::build(&m));
        let hit = |x| bvh.any_hit([x, 3., 0.], [0., 0., 1.], 0., 2., None);
        assert_eq!(hit(1.5), None);
        assert_eq!(hit(3.).as_deref(), Some("slab:1"));
        assert_eq!(hit(5.5).as_deref(), Some("slab:1"));
    }

    #[test]
    fn report_distinguishes_unchecked_routes_unlocated_sites_and_empty_models() {
        let cfg = NormsConfig::default();
        let empty = evaluate_norms(&BimboModel::empty_site("site:1", "Site"), &cfg);
        assert_eq!(empty.overall_status, NormStatus::NotApplicable);
        assert!(empty.findings.is_empty());

        let mut m = base_norm_model();
        if let Entity::Site(site) = Arc::make_mut(m.entities.get_mut("site:1").unwrap()) {
            site.world = None;
        }
        let report = evaluate_norms(&m, &cfg);
        assert_eq!(report.fire.checked_egress_spaces, 0);
        assert_eq!(report.fire.unchecked_egress_spaces, 2);
        assert_eq!(report.fire.status, NormStatus::InsufficientData);
        assert_eq!(report.insolation.status, NormStatus::InsufficientData);
        assert_eq!(report.insolation.world_source, "defaultMoscow");
        assert!(report
            .findings
            .iter()
            .any(|f| f.rule_code == "INSOLATION_LOCATION"));
        assert!(!report
            .findings
            .iter()
            .any(|f| f.domain == "insolation" && f.severity == NormStatus::Fail));
    }

    #[test]
    fn apartment_assessment_keeps_window_evidence_and_unzoned_rooms() {
        let mut m = base_norm_model();
        let cfg = NormsConfig::default();
        let report = evaluate_norms(&m, &cfg);
        let room = report
            .findings
            .iter()
            .find(|f| f.rule_code == "NORM_INSOLATION")
            .unwrap();
        assert_eq!(room.entity_ids, ["sp:north"]);
        let mut zone = bimbo_schema::ZoneEntity {
            id: "zone:1".into(),
            name: "Apartment".into(),
            parent: Some("st:1".into()),
            meta: EntityMeta::default(),
            kind: bimbo_schema::ZoneKind::Apartment,
            space_ids: vec!["sp:south".into()],
            unit_code: None,
            color: None,
        };
        m.entities
            .insert(zone.id.clone(), Arc::new(Entity::Zone(zone.clone())));
        let report = evaluate_norms(&m, &cfg);
        assert_eq!(report.insolation.apartments[0].status, NormStatus::Pass);
        assert_eq!(report.insolation.status, NormStatus::Fail);
        zone.space_ids.push("sp:north".into());
        m.entities
            .insert(zone.id.clone(), Arc::new(Entity::Zone(zone)));
        let report = evaluate_norms(&m, &cfg);
        assert_eq!(report.insolation.failed_windows, 1);
        assert_eq!(report.insolation.status, NormStatus::Pass);
        assert!(!report
            .findings
            .iter()
            .any(|f| f.rule_code == "NORM_INSOLATION"));
        m.entities.remove("open:south");
        let report = evaluate_norms(&m, &cfg);
        let flat = report
            .findings
            .iter()
            .find(|f| f.rule_code == "NORM_INSOLATION")
            .unwrap();
        assert_eq!(flat.entity_ids, ["zone:1"]);
    }

    #[test]
    fn insolation_and_keo_distinguish_orientation_and_shading() {
        let open = base_norm_model();
        let r_open = evaluate_norms(&open, &NormsConfig::default());
        let w_s = r_open
            .insolation
            .windows
            .iter()
            .find(|w| w.opening_id == "open:south")
            .unwrap();
        let w_n = r_open
            .insolation
            .windows
            .iter()
            .find(|w| w.opening_id == "open:north")
            .unwrap();
        assert_eq!(w_s.status, NormStatus::Pass, "{w_s:?}");
        assert!(w_s.max_continuous_minutes >= 120);
        assert_eq!(w_n.status, NormStatus::Fail);
        assert_eq!(w_n.total_minutes, 0);

        let keo_s = r_open
            .keo
            .spaces
            .iter()
            .find(|s| s.space_id == "sp:south")
            .unwrap();
        assert_eq!(keo_s.status, NormStatus::Pass, "{keo_s:?}");
        assert!(keo_s.keo_pct >= 0.5);

        // Place tall neighboring Mass directly south of south window
        let mut shaded = open;
        shaded.entities.insert(
            "mass:tower".into(),
            Arc::new(Entity::Mass(MassEntity {
                id: "mass:tower".into(),
                name: "Neighbor Tower".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                operation: MassOperation::Solid,
                usage: MassUsage::Residential,
                form: MassForm::Extruded {
                    base: rect(-10.0, -12.0, 16.0, -3.0),
                    base_offset: 0.0,
                    height: 30.0,
                },
                nominal_depth: None,
            })),
        );
        let r_shaded = evaluate_norms(&shaded, &NormsConfig::default());
        let w_s2 = r_shaded
            .insolation
            .windows
            .iter()
            .find(|w| w.opening_id == "open:south")
            .unwrap();
        assert_eq!(w_s2.status, NormStatus::Fail);
        assert!(w_s2.occluder_ids.contains(&"mass:tower".to_owned()));
        let keo_s2 = r_shaded
            .keo
            .spaces
            .iter()
            .find(|s| s.space_id == "sp:south")
            .unwrap();
        assert!(keo_s2.keo_pct < keo_s.keo_pct);
    }

    #[test]
    fn l_shaped_corridor_and_parking_headroom_ramp_checks() {
        // L-shaped corridor with 2.0 m main wing and 0.9 m narrow bottleneck leg
        let l_corridor = Polygon2 {
            outer: vec![
                [0.0, 0.0],
                [8.0, 0.0],
                [8.0, 2.0],
                [0.9, 2.0],
                [0.9, 6.0],
                [0.0, 6.0],
            ],
            holes: Vec::new(),
        };
        let w = corridor_clear_width_m(&l_corridor);
        assert!(w < 1.1 && w > 0.7, "expected ~0.9 m bottleneck, got {w}");

        let mut m = base_norm_model();
        m.entities.insert(
            "prof:beam".into(),
            Arc::new(Entity::ProfileType(ProfileTypeEntity {
                id: "prof:beam".into(),
                name: "Beam 600".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                usage: ProfileUsage::Structural,
                profile: Profile2::Rect {
                    width: 0.4,
                    height: 0.8,
                },
                material_id: "mat:c".into(),
                roughness_m: None,
                insulation_material_id: None,
            })),
        );
        m.entities.insert(
            "st:park".into(),
            Arc::new(Entity::Storey(StoreyEntity {
                id: "st:park".into(),
                name: "Basement Parking".into(),
                parent: Some("b:1".into()),
                meta: EntityMeta::default(),
                elevation: -3.0,
                height: 3.0,
                kind: StoreyKind::Basement,
            })),
        );
        m.entities.insert(
            "sp:park1".into(),
            Arc::new(Entity::Space(SpaceEntity {
                id: "sp:park1".into(),
                name: "ММ-1".into(),
                parent: Some("st:park".into()),
                meta: EntityMeta::default(),
                function: SpaceFunction::Parking,
                number: Some("P-01".into()),
                geometry: rect(0.0, 0.0, 2.5, 5.3),
                base_offset: 0.0,
                height: 2.8,
                unheated: true,
                boundary_walls: Vec::new(),
            })),
        );
        // Low beam at local z=2.2 (bottom at 1.8m)
        m.entities.insert(
            "mem:low".into(),
            Arc::new(Entity::Member(MemberEntity {
                id: "mem:low".into(),
                name: "Low Beam".into(),
                parent: Some("st:park".into()),
                meta: EntityMeta::default(),
                type_id: "prof:beam".into(),
                role: MemberRole::Beam,
                curve: Curve3::Line {
                    start: [0.0, 2.5, 2.2],
                    end: [3.0, 2.5, 2.2],
                },
                roll_rad: 0.0,
                justify: bimbo_schema::SectionJustify::Center,
                start_setback: 0.0,
                end_setback: 0.0,
                join_policy: JoinPolicy::Auto,
            })),
        );
        m.entities.insert(
            "sttype:1".into(),
            Arc::new(Entity::StairType(StairTypeEntity {
                id: "sttype:1".into(),
                name: "Ramp".into(),
                parent: Some("site:1".into()),
                meta: EntityMeta::default(),
                construction: StairConstruction::Monolithic,
                min_tread: 0.3,
                max_riser: 0.15,
                waist_thickness: 0.2,
                material_id: "mat:c".into(),
                default_railing_profile_id: None,
            })),
        );
        // Steep 25% ramp, narrow 3.0m
        m.entities.insert(
            "ramp:1".into(),
            Arc::new(Entity::Ramp(RampEntity {
                id: "ramp:1".into(),
                name: "Паркинг рампа".into(),
                parent: Some("st:park".into()),
                meta: EntityMeta::default(),
                type_id: "sttype:1".into(),
                base_offset: 0.0,
                parts: vec![RampPart::Run {
                    path: Curve2::line([10.0, 0.0], [22.0, 0.0]),
                    width: 3.0,
                    start_z: 0.0,
                    end_z: 3.0,
                }],
                max_allowed_slope: None,
            })),
        );

        let report = evaluate_norms(&m, &NormsConfig::default());
        assert!(report
            .parking
            .findings
            .iter()
            .any(|f| f.rule_code == "PARKING_HEADROOM"));
        assert!(report
            .parking
            .findings
            .iter()
            .any(|f| f.rule_code == "PARKING_RAMP_SLOPE"));
        assert!(report
            .parking
            .findings
            .iter()
            .any(|f| f.rule_code == "PARKING_RAMP_WIDTH"));
    }

    #[test]
    fn fire_egress_distance_and_width_checks() {
        use bimbo_schema::{StairEntity, StairPart};

        let mut m = base_norm_model();
        // Isolated living room with no door at all -> FIRE_NO_EGRESS
        m.entities.insert(
            "sp:no_exit".into(),
            Arc::new(Entity::Space(SpaceEntity {
                id: "sp:no_exit".into(),
                name: "Комната без выхода".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                number: Some("103".into()),
                function: SpaceFunction::Living,
                geometry: rect(20.0, 20.0, 24.0, 24.0),
                base_offset: 0.0,
                height: 3.0,
                unheated: false,
                boundary_walls: Vec::new(),
            })),
        );

        // Corridor 35m long feeding an exit stair
        m.entities.insert(
            "sp:corr".into(),
            Arc::new(Entity::Space(SpaceEntity {
                id: "sp:corr".into(),
                name: "Длинный коридор".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                number: Some("C-1".into()),
                function: SpaceFunction::Corridor,
                geometry: rect(0.0, 0.0, 35.0, 2.0),
                base_offset: 0.0,
                height: 3.0,
                unheated: false,
                boundary_walls: Vec::new(),
            })),
        );
        // Far office room connected to corridor end (x=34), stair at x=1 -> travel ~ 33m > 25m
        m.entities.insert(
            "sp:far".into(),
            Arc::new(Entity::Space(SpaceEntity {
                id: "sp:far".into(),
                name: "Дальний кабинет".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                number: Some("104".into()),
                function: SpaceFunction::Office,
                geometry: rect(31.0, 2.0, 35.0, 6.0),
                base_offset: 0.0,
                height: 3.0,
                unheated: false,
                boundary_walls: Vec::new(),
            })),
        );
        // Separating wall between far room and corridor at y=2
        m.entities.insert(
            "wall:sep".into(),
            Arc::new(Entity::Wall(WallEntity {
                id: "wall:sep".into(),
                name: "Перегородка".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([30.0, 2.0], [36.0, 2.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            })),
        );
        // Narrow door (0.65m < 0.80m) connecting far office to corridor
        m.entities.insert(
            "open:narrow_door".into(),
            Arc::new(Entity::Opening(OpeningEntity {
                id: "open:narrow_door".into(),
                name: "Узкая дверь".into(),
                parent: Some("wall:sep".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 3.0,
                    sill_height: 0.0,
                    width: 0.65,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: false,
            })),
        );
        // Stairwell exit space [-4..0, 0..2] with narrow stair -> exit_node
        m.entities.insert(
            "sp:stair".into(),
            Arc::new(Entity::Space(SpaceEntity {
                id: "sp:stair".into(),
                name: "Лестничная клетка".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                number: Some("ST-1".into()),
                function: SpaceFunction::Stairwell,
                geometry: rect(-4.0, 0.0, 0.0, 2.0),
                base_offset: 0.0,
                height: 3.0,
                unheated: false,
                boundary_walls: Vec::new(),
            })),
        );
        m.entities.insert(
            "wall:exit".into(),
            Arc::new(Entity::Wall(WallEntity {
                id: "wall:exit".into(),
                name: "Выход на ЛК".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "asm:w".into(),
                curve: Curve2::line([0.0, 0.0], [0.0, 2.0]),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                alignment: WallAlignment::Center,
                structural: false,
                room_bounding: true,
                join_policy: JoinPolicy::Auto,
                slant_rad: 0.0,
            })),
        );
        m.entities.insert(
            "open:exit_door".into(),
            Arc::new(Entity::Opening(OpeningEntity {
                id: "open:exit_door".into(),
                name: "Дверь ЛК".into(),
                parent: Some("wall:exit".into()),
                meta: EntityMeta::default(),
                kind: OpeningKind::Door,
                type_id: None,
                placement: OpeningPlacement::Wall {
                    offset_along_axis: 0.5,
                    sill_height: 0.0,
                    width: 1.0,
                    height: 2.1,
                },
                flip_facing: false,
                flip_hand: false,
            })),
        );
        // Narrow stair inside stairwell [-3.5.. -0.5, 1.0] with width 0.85m (< 1.05m)
        m.entities.insert(
            "stair:narrow".into(),
            Arc::new(Entity::Stair(StairEntity {
                id: "stair:narrow".into(),
                name: "Узкая лестница".into(),
                parent: Some("st:1".into()),
                meta: EntityMeta::default(),
                type_id: "sttype:1".into(),
                base_offset: 0.0,
                span: VerticalSpan::Fixed { height: 3.0 },
                parts: vec![StairPart::Flight {
                    path: Curve2::line([-3.5, 1.0], [-0.5, 1.0]),
                    width: 0.85,
                    riser_count: 18,
                    start_z: 0.0,
                    end_z: 3.0,
                }],
            })),
        );

        let report = evaluate_norms(&m, &NormsConfig::default());
        let codes: Vec<&str> = report
            .fire
            .findings
            .iter()
            .map(|f| f.rule_code.as_str())
            .collect();
        assert!(codes.contains(&"FIRE_NO_EGRESS"), "got {codes:?}");
        assert!(codes.contains(&"FIRE_EGRESS_DISTANCE"), "got {codes:?}");
        assert!(codes.contains(&"FIRE_DOOR_WIDTH"), "got {codes:?}");
        assert!(codes.contains(&"FIRE_STAIR_WIDTH"), "got {codes:?}");
    }
}
