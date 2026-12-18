use bimbo_intents::{compile_intent, BatchItem, Intent, SequentialIdGenerator};
use bimbo_schema::{
    apply_patch, validate_model, AssemblyUsage, BimboModel, BuildingKind, LayerRole,
    MaterialCategory, MaterialLayer, MepDomain, MepNodeKind, MepSegmentKind, OpeningKind,
    Placement2, Polygon2, Profile2, ProfileUsage, Region2, SlabKind, SpaceFunction, StoreyKind,
    VerticalSpan, WallAlignment, WorldPlacement,
};
use factory_vcs::{
    ActorType, MergeRequestRecord, RepoRecord, ReviewAnchor, ReviewSeverity, ReviewSource,
    StandardsConfig,
};
use serde::Serialize;

use crate::error::FactoryApiError;
use crate::state::FactoryState;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoSeedResult {
    pub repo: RepoRecord,
    pub branches: Vec<String>,
    pub mr_numbers: Vec<u64>,
    pub message: String,
}

fn rect_region(x0: f64, y0: f64, x1: f64, y1: f64) -> Region2 {
    Region2::Polygon(Polygon2 {
        outer: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        holes: vec![],
    })
}

fn apply_items(model: &BimboModel, items: Vec<BatchItem>) -> Result<BimboModel, FactoryApiError> {
    let mut gen = SequentialIdGenerator::new();
    let compiled = compile_intent(model, &Intent::Batch { items }, "demo-seed", &mut gen)?;
    let next = apply_patch(model, &compiled.patch).map_err(|e| {
        FactoryApiError::from(factory_vcs::VcsError::InvalidArgument(e.to_string()))
    })?;
    if let Err(errors) = validate_model(&next) {
        return Err(FactoryApiError::from(factory_vcs::VcsError::Validation(
            errors,
        )));
    }
    Ok(next)
}

fn item(intent: Intent) -> BatchItem {
    BatchItem {
        as_ref: None,
        intent: Box::new(intent),
    }
}

fn build_main_model() -> Result<BimboModel, FactoryApiError> {
    let base = BimboModel::empty_site("site:main", "ЖК Речной — Участок 1");
    let mut items = vec![
        item(Intent::UpdateSite {
            name: Some("ЖК Речной — Участок 1".into()),
            world: Some(Some(WorldPlacement {
                latitude: 59.9343,
                longitude: 30.3351,
                elevation: 12.0,
                true_north_rad: 0.0,
            })),
            boundary: Some(Some(rect_region(-4.0, -4.0, 20.0, 16.0))),
            meta: None,
        }),
        item(Intent::CreateMaterial {
            id: Some("mat:conc".into()),
            name: "Железобетон B25".into(),
            category: MaterialCategory::Concrete,
            color: "#B8BDC2".into(),
            opacity: 1.0,
            density_kg_m3: Some(2400.0),
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: Some("B25".into()),
            meta: None,
        }),
        item(Intent::CreateMaterial {
            id: Some("mat:brick".into()),
            name: "Облицовочный кирпич".into(),
            category: MaterialCategory::Brick,
            color: "#D6B49A".into(),
            opacity: 1.0,
            density_kg_m3: Some(1800.0),
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: None,
            meta: None,
        }),
        item(Intent::CreateMaterial {
            id: Some("mat:glass".into()),
            name: "Витражное стекло".into(),
            category: MaterialCategory::Glass,
            color: "#7CC4E8".into(),
            opacity: 0.35,
            density_kg_m3: None,
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: None,
            meta: None,
        }),
        item(Intent::CreateMaterial {
            id: Some("mat:wood".into()),
            name: "Дерево (двери)".into(),
            category: MaterialCategory::Timber,
            color: "#9C6B3B".into(),
            opacity: 1.0,
            density_kg_m3: Some(650.0),
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: None,
            meta: None,
        }),
        item(Intent::CreateMaterial {
            id: Some("mat:steel".into()),
            name: "Сталь воздуховодов".into(),
            category: MaterialCategory::Steel,
            color: "#4A5C6A".into(),
            opacity: 1.0,
            density_kg_m3: Some(7850.0),
            thermal_conductivity_wmk: None,
            fire_class: None,
            strength_grade: None,
            meta: None,
        }),
        item(Intent::CreateAssemblyType {
            id: Some("asm:wall_ext".into()),
            name: "Наружная стена 300 мм".into(),
            usage: AssemblyUsage::Wall,
            layers: vec![
                MaterialLayer {
                    material_id: "mat:conc".into(),
                    thickness: 0.2,
                    role: LayerRole::Structure,
                },
                MaterialLayer {
                    material_id: "mat:brick".into(),
                    thickness: 0.1,
                    role: LayerRole::Cladding,
                },
            ],
            fire_rating: Some("REI 90".into()),
            acoustic_rw_db: Some(52.0),
            meta: None,
        }),
        item(Intent::CreateAssemblyType {
            id: Some("asm:wall_int".into()),
            name: "Перегородка 150 мм".into(),
            usage: AssemblyUsage::Wall,
            layers: vec![MaterialLayer {
                material_id: "mat:conc".into(),
                thickness: 0.15,
                role: LayerRole::Structure,
            }],
            fire_rating: None,
            acoustic_rw_db: Some(44.0),
            meta: None,
        }),
        item(Intent::CreateAssemblyType {
            id: Some("asm:slab".into()),
            name: "Плита перекрытия 250 мм".into(),
            usage: AssemblyUsage::Slab,
            layers: vec![MaterialLayer {
                material_id: "mat:conc".into(),
                thickness: 0.25,
                role: LayerRole::Structure,
            }],
            fire_rating: Some("REI 90".into()),
            acoustic_rw_db: None,
            meta: None,
        }),
        item(Intent::CreateProfileType {
            id: Some("prof:col_400".into()),
            name: "Колонна 400×400".into(),
            usage: ProfileUsage::Structural,
            profile: Profile2::Rect {
                width: 0.4,
                height: 0.4,
            },
            material_id: "mat:conc".into(),
            roughness_m: None,
            insulation_material_id: None,
            meta: None,
        }),
        item(Intent::CreateProfileType {
            id: Some("prof:duct".into()),
            name: "Воздуховод Ø240".into(),
            usage: ProfileUsage::Duct,
            profile: Profile2::Circle { radius: 0.12 },
            material_id: "mat:steel".into(),
            roughness_m: None,
            insulation_material_id: None,
            meta: None,
        }),
        item(Intent::CreateOpeningType {
            id: Some("otype:win".into()),
            name: "Окно 1800×1500".into(),
            kind: OpeningKind::Window,
            default_width: 1.8,
            default_height: 1.5,
            default_sill: 0.9,
            operation: Default::default(),
            frame_material_id: Some("mat:steel".into()),
            panel_material_id: Some("mat:glass".into()),
            family_type_id: None,
            fire_rating: None,
            u_value_wm2k: None,
            acoustic_rw_db: None,
            meta: None,
        }),
        item(Intent::CreateOpeningType {
            id: Some("otype:door".into()),
            name: "Дверь 1000×2100".into(),
            kind: OpeningKind::Door,
            default_width: 1.0,
            default_height: 2.1,
            default_sill: 0.0,
            operation: Default::default(),
            frame_material_id: Some("mat:wood".into()),
            panel_material_id: Some("mat:wood".into()),
            family_type_id: None,
            fire_rating: None,
            u_value_wm2k: None,
            acoustic_rw_db: None,
            meta: None,
        }),
        item(Intent::CreateBuilding {
            id: Some("bldg:sec1".into()),
            name: "Жилой дом — Секция 1".into(),
            placement: Placement2::default(),
            kind: BuildingKind::Residential,
            meta: None,
        }),
        item(Intent::CreateStorey {
            id: Some("storey:1".into()),
            parent_id: None,
            building_id: Some("bldg:sec1".into()),
            section_id: None,
            name: "Этаж 1".into(),
            elevation: 0.0,
            height: 3.0,
            kind: StoreyKind::Ground,
            meta: None,
        }),
        item(Intent::CreateStorey {
            id: Some("storey:2".into()),
            parent_id: None,
            building_id: Some("bldg:sec1".into()),
            section_id: None,
            name: "Этаж 2".into(),
            elevation: 3.0,
            height: 3.0,
            kind: StoreyKind::Typical,
            meta: None,
        }),
        item(Intent::CreateShaft {
            id: Some("shaft:hvac".into()),
            parent_id: None,
            building_id: Some("bldg:sec1".into()),
            section_id: None,
            name: "Вентшахта ОВ-1".into(),
            geometry: rect_region(14.0, 5.4, 15.0, 6.6),
            base_storey_id: "storey:1".into(),
            base_offset: 0.0,
            top_storey_id: "storey:2".into(),
            top_offset: 0.0,
            meta: None,
        }),
    ];

    // Add typical floors 1 and 2
    for fl in [1u8, 2u8] {
        let storey_id = format!("storey:{fl}");
        items.push(item(Intent::CreateSlab {
            id: Some(format!("slab:{fl}_floor")),
            storey_id: storey_id.clone(),
            type_id: "asm:slab".into(),
            name: format!("Плита перекрытия Э{fl}"),
            kind: SlabKind::Floor,
            geometry: rect_region(0.0, 0.0, 16.0, 12.0),
            elevation_offset: 0.0,
            slope: None,
            structural: true,
            meta: None,
        }));

        // Exterior walls (perimeter inset by 0.15m)
        let ext_walls = [
            ("s", [0.15, 0.15], [15.85, 0.15], "Южная наружная стена"),
            (
                "e",
                [15.85, 0.15],
                [15.85, 11.85],
                "Восточная наружная стена",
            ),
            (
                "n",
                [15.85, 11.85],
                [0.15, 11.85],
                "Северная наружная стена",
            ),
            ("w", [0.15, 11.85], [0.15, 0.15], "Западная наружная стена"),
        ];
        for (suffix, start, end, title) in ext_walls {
            items.push(item(Intent::CreateWall {
                id: Some(format!("wall:{fl}_{suffix}")),
                storey_id: storey_id.clone(),
                type_id: "asm:wall_ext".into(),
                name: format!("{title} Э{fl}"),
                curve: None,
                start: Some(start),
                end: Some(end),
                base_offset: 0.0,
                span: Some(VerticalSpan::Fixed { height: 2.75 }),
                height: None,
                alignment: WallAlignment::Center,
                structural: true,
                room_bounding: true,
                join_policy: Default::default(),
                slant_rad: 0.0,
                meta: None,
            }));
        }

        // Windows on south & north facades
        for (idx, offset) in [2.2, 6.2, 11.8].iter().enumerate() {
            items.push(item(Intent::CreateOpening {
                id: Some(format!("open:{fl}_ws_{idx}")),
                host_id: Some(format!("wall:{fl}_s")),
                wall_id: None,
                name: format!("Окно ЮГ-{idx} Э{fl}"),
                kind: OpeningKind::Window,
                type_id: Some("otype:win".into()),
                placement: None,
                offset_along_axis: Some(*offset),
                sill_height: Some(0.9),
                width: Some(1.8),
                height: Some(1.5),
                flip_facing: false,
                flip_hand: false,
                meta: None,
            }));
            items.push(item(Intent::CreateOpening {
                id: Some(format!("open:{fl}_wn_{idx}")),
                host_id: Some(format!("wall:{fl}_n")),
                wall_id: None,
                name: format!("Окно СЕВ-{idx} Э{fl}"),
                kind: OpeningKind::Window,
                type_id: Some("otype:win".into()),
                placement: None,
                offset_along_axis: Some(*offset),
                sill_height: Some(0.9),
                width: Some(1.8),
                height: Some(1.5),
                flip_facing: false,
                flip_hand: false,
                meta: None,
            }));
        }

        // Interior corridor and apartment divider walls
        items.push(item(Intent::CreateWall {
            id: Some(format!("wall:{fl}_corr_s")),
            storey_id: storey_id.clone(),
            type_id: "asm:wall_int".into(),
            name: format!("Стена коридора (юг) Э{fl}"),
            curve: None,
            start: Some([0.3, 5.0]),
            end: Some([15.7, 5.0]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.75 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }));
        items.push(item(Intent::CreateWall {
            id: Some(format!("wall:{fl}_corr_n")),
            storey_id: storey_id.clone(),
            type_id: "asm:wall_int".into(),
            name: format!("Стена коридора (север) Э{fl}"),
            curve: None,
            start: Some([0.3, 7.0]),
            end: Some([15.7, 7.0]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.75 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }));
        items.push(item(Intent::CreateWall {
            id: Some(format!("wall:{fl}_apt_div_s")),
            storey_id: storey_id.clone(),
            type_id: "asm:wall_int".into(),
            name: format!("Межкомнатная перегородка (юг) Э{fl}"),
            curve: None,
            start: Some([8.0, 0.3]),
            end: Some([8.0, 4.92]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.75 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }));
        items.push(item(Intent::CreateWall {
            id: Some(format!("wall:{fl}_apt_div_n")),
            storey_id: storey_id.clone(),
            type_id: "asm:wall_int".into(),
            name: format!("Межкомнатная перегородка (север) Э{fl}"),
            curve: None,
            start: Some([8.0, 7.08]),
            end: Some([8.0, 11.7]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.75 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: false,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }));

        // Doors along corridor
        items.push(item(Intent::CreateOpening {
            id: Some(format!("open:{fl}_d_sw")),
            host_id: Some(format!("wall:{fl}_corr_s")),
            wall_id: None,
            name: format!("Дверь Кв.ЮЗ Э{fl}"),
            kind: OpeningKind::Door,
            type_id: Some("otype:door".into()),
            placement: None,
            offset_along_axis: Some(3.0),
            sill_height: Some(0.0),
            width: Some(1.0),
            height: Some(2.1),
            flip_facing: false,
            flip_hand: false,
            meta: None,
        }));
        items.push(item(Intent::CreateOpening {
            id: Some(format!("open:{fl}_d_se")),
            host_id: Some(format!("wall:{fl}_corr_s")),
            wall_id: None,
            name: format!("Дверь Кв.ЮВ Э{fl}"),
            kind: OpeningKind::Door,
            type_id: Some("otype:door".into()),
            placement: None,
            offset_along_axis: Some(11.5),
            sill_height: Some(0.0),
            width: Some(1.0),
            height: Some(2.1),
            flip_facing: false,
            flip_hand: false,
            meta: None,
        }));

        // Columns placed cleanly along corridor south line
        for (cidx, cx) in [4.0, 12.0].iter().enumerate() {
            items.push(item(Intent::CreateColumn {
                id: Some(format!("col:{fl}_{cidx}")),
                storey_id: storey_id.clone(),
                type_id: "prof:col_400".into(),
                name: format!("Колонна К-{fl}.{}", cidx + 1),
                base: [*cx, 3.8],
                top_delta: None,
                rotation_z: 0.0,
                base_offset: 0.0,
                span: Some(VerticalSpan::Fixed { height: 2.75 }),
                height: None,
                structural: true,
                room_bounding: true,
                meta: None,
            }));
        }

        // Spaces (all meeting standard)
        let spaces = [
            (
                format!("space:{fl}_living_sw"),
                format!("Гостиная ЮЗ Э{fl}"),
                SpaceFunction::Living,
                format!("{fl}01"),
                rect_region(0.35, 0.35, 7.85, 4.85),
            ),
            (
                format!("space:{fl}_bedroom_se"),
                format!("Спальня ЮВ Э{fl}"),
                SpaceFunction::Bedroom,
                format!("{fl}02"),
                rect_region(8.15, 0.35, 15.65, 4.85),
            ),
            (
                format!("space:{fl}_corridor"),
                format!("Межквартирный коридор Э{fl}"),
                SpaceFunction::Corridor,
                format!("{fl}03"),
                rect_region(0.35, 5.15, 15.65, 6.85),
            ),
            (
                format!("space:{fl}_kitchen_nw"),
                format!("Кухня СЗ Э{fl}"),
                SpaceFunction::Kitchen,
                format!("{fl}04"),
                rect_region(0.35, 7.15, 7.85, 11.65),
            ),
            (
                format!("space:{fl}_living_ne"),
                format!("Гостиная СВ Э{fl}"),
                SpaceFunction::Living,
                format!("{fl}05"),
                rect_region(8.15, 7.15, 15.65, 11.65),
            ),
        ];
        for (sid, sname, func, num, geom) in spaces {
            items.push(item(Intent::CreateSpace {
                id: Some(sid),
                storey_id: storey_id.clone(),
                name: sname,
                function: func,
                number: Some(num),
                geometry: geom,
                base_offset: 0.0,
                height: Some(2.75),
                unheated: false,
                meta: None,
            }));
        }
    }

    // Roof on storey 2
    items.push(item(Intent::CreateSlab {
        id: Some("slab:2_roof".into()),
        storey_id: "storey:2".into(),
        type_id: "asm:slab".into(),
        name: "Кровля (уровень 2)".into(),
        kind: SlabKind::Roof,
        geometry: rect_region(0.0, 0.0, 16.0, 12.0),
        elevation_offset: 3.0,
        slope: None,
        structural: true,
        meta: None,
    }));

    // Clean HVAC supply trunk on Floor 1
    items.push(item(Intent::CreateMepSystem {
        id: Some("sys:hvac".into()),
        parent_id: None,
        name: "Приточная вентиляция П1".into(),
        domain: MepDomain::HvacSupply,
        color: "#0EA5E9".into(),
        source_instance_id: None,
        specs: None,
        meta: None,
    }));
    items.push(item(Intent::CreateMepNode {
        id: Some("mnode:1_start".into()),
        system_id: "sys:hvac".into(),
        name: "Магистраль П1 (ввод)".into(),
        position: [1.5, 6.0, 2.45],
        kind: MepNodeKind::Cap,
        storey_id: Some("storey:1".into()),
        port_ref: None,
        fitting_instance_id: None,
        meta: None,
    }));
    items.push(item(Intent::CreateMepNode {
        id: Some("mnode:1_riser".into()),
        system_id: "sys:hvac".into(),
        name: "Узел стояка П1 Э1".into(),
        position: [14.5, 6.0, 2.45],
        kind: MepNodeKind::Cap,
        storey_id: Some("storey:1".into()),
        port_ref: None,
        fitting_instance_id: None,
        meta: None,
    }));
    items.push(item(Intent::CreateMepSegment {
        id: Some("mseg:1_main".into()),
        system_id: "sys:hvac".into(),
        name: Some("Магистраль П1 Э1".into()),
        kind: MepSegmentKind::Duct,
        type_id: "prof:duct".into(),
        start_node_id: "mnode:1_start".into(),
        end_node_id: "mnode:1_riser".into(),
        mid_point: None,
        roll_rad: 0.0,
        insulation_thickness: None,
        hosted_in_carrier_id: None,
        meta: None,
    }));

    apply_items(&base, items)
}

fn build_mr1_level3_arch(main_model: &BimboModel) -> Result<BimboModel, FactoryApiError> {
    let items = vec![
        item(Intent::DeleteEntity {
            id: "slab:2_roof".into(),
            cascade: false,
        }),
        item(Intent::CreateStorey {
            id: Some("storey:3".into()),
            parent_id: None,
            building_id: Some("bldg:sec1".into()),
            section_id: None,
            name: "Этаж 3 (надстройка)".into(),
            elevation: 6.0,
            height: 2.55, // Triggers STOREY_HEIGHT_TOO_LOW (< 2.7m)
            kind: StoreyKind::Typical,
            meta: None,
        }),
        item(Intent::UpdateShaft {
            id: "shaft:hvac".into(),
            name: None,
            geometry: None,
            base_storey_id: None,
            base_offset: None,
            top_storey_id: Some("storey:3".into()),
            top_offset: Some(0.5),
            meta: None,
        }),
        item(Intent::CreateSlab {
            id: Some("slab:3_floor".into()),
            storey_id: "storey:3".into(),
            type_id: "asm:slab".into(),
            name: "Плита перекрытия Э3".into(),
            kind: SlabKind::Floor,
            geometry: rect_region(0.0, 0.0, 16.0, 12.0),
            elevation_offset: 0.0,
            slope: None,
            structural: true,
            meta: None,
        }),
        item(Intent::CreateSlab {
            id: Some("slab:3_roof".into()),
            storey_id: "storey:3".into(),
            type_id: "asm:slab".into(),
            name: "Кровля (уровень 3)".into(),
            kind: SlabKind::Roof,
            geometry: rect_region(0.0, 0.0, 16.0, 12.0),
            elevation_offset: 2.55,
            slope: None,
            structural: true,
            meta: None,
        }),
        item(Intent::CreateWall {
            id: Some("wall:3_s".into()),
            storey_id: "storey:3".into(),
            type_id: "asm:wall_ext".into(),
            name: "Южная наружная стена Э3".into(),
            curve: None,
            start: Some([0.15, 0.15]),
            end: Some([15.85, 0.15]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.3 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: true,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }),
        item(Intent::CreateWall {
            id: Some("wall:3_e".into()),
            storey_id: "storey:3".into(),
            type_id: "asm:wall_ext".into(),
            name: "Восточная наружная стена Э3".into(),
            curve: None,
            start: Some([15.85, 0.15]),
            end: Some([15.85, 11.85]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.3 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: true,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }),
        item(Intent::CreateWall {
            id: Some("wall:3_n".into()),
            storey_id: "storey:3".into(),
            type_id: "asm:wall_ext".into(),
            name: "Северная наружная стена Э3".into(),
            curve: None,
            start: Some([15.85, 11.85]),
            end: Some([0.15, 11.85]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.3 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: true,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }),
        item(Intent::CreateWall {
            id: Some("wall:3_w".into()),
            storey_id: "storey:3".into(),
            type_id: "asm:wall_ext".into(),
            name: "Западная наружная стена Э3".into(),
            curve: None,
            start: Some([0.15, 11.85]),
            end: Some([0.15, 0.15]),
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.3 }),
            height: None,
            alignment: WallAlignment::Center,
            structural: true,
            room_bounding: true,
            join_policy: Default::default(),
            slant_rad: 0.0,
            meta: None,
        }),
        item(Intent::CreateOpening {
            id: Some("open:3_ws_0".into()),
            host_id: Some("wall:3_s".into()),
            wall_id: None,
            name: "Окно ЮГ Э3".into(),
            kind: OpeningKind::Window,
            type_id: Some("otype:win".into()),
            placement: None,
            offset_along_axis: Some(4.5),
            sill_height: Some(0.8),
            width: Some(2.4),
            height: Some(1.3),
            flip_facing: false,
            flip_hand: false,
            meta: None,
        }),
        item(Intent::CreateColumn {
            id: Some("col:3_c1".into()),
            storey_id: "storey:3".into(),
            type_id: "prof:col_400".into(),
            name: "Колонна К-3.1 (центр)".into(),
            base: [6.0, 6.0],
            top_delta: None,
            rotation_z: 0.0,
            base_offset: 0.0,
            span: Some(VerticalSpan::Fixed { height: 2.3 }),
            height: None,
            structural: true,
            room_bounding: true,
            meta: None,
        }),
        item(Intent::CreateSpace {
            id: Some("space:3_living".into()),
            storey_id: "storey:3".into(),
            name: "Гостиная 301".into(),
            function: SpaceFunction::Living,
            number: Some("301".into()),
            geometry: rect_region(0.4, 0.4, 8.2, 4.6),
            base_offset: 0.0,
            height: Some(2.3),
            unheated: false,
            meta: None,
        }),
        item(Intent::CreateSpace {
            id: Some("space:3_corridor".into()),
            storey_id: "storey:3".into(),
            name: "Коридор Э3".into(),
            function: SpaceFunction::Corridor,
            number: Some("302".into()),
            geometry: rect_region(0.5, 5.1, 13.5, 6.2), // 1.1m wide -> CORRIDOR_TOO_NARROW
            base_offset: 0.0,
            height: Some(2.3),
            unheated: false,
            meta: None,
        }),
        item(Intent::CreateSpace {
            id: Some("space:3_bedroom".into()),
            storey_id: "storey:3".into(),
            name: "Спальня 303".into(),
            function: SpaceFunction::Bedroom,
            number: Some("303".into()),
            geometry: rect_region(9.0, 7.6, 12.0, 9.85), // 3.0 x 2.25 = 6.75 m² -> ROOM_AREA_TOO_SMALL
            base_offset: 0.0,
            height: Some(2.3),
            unheated: false,
            meta: None,
        }),
    ];
    apply_items(main_model, items)
}

fn build_mr1_level3_mep(arch_model: &BimboModel) -> Result<BimboModel, FactoryApiError> {
    let items = vec![
        item(Intent::UpdateMepNode {
            id: "mnode:1_riser".into(),
            name: None,
            position: None,
            kind: Some(MepNodeKind::Elbow),
            storey_id: None,
            port_ref: None,
            fitting_instance_id: None,
            meta: None,
        }),
        item(Intent::CreateMepNode {
            id: Some("mnode:3_riser".into()),
            system_id: "sys:hvac".into(),
            name: "Стояк П1 Э3 (шахта)".into(),
            position: [14.5, 6.0, 7.6],
            kind: MepNodeKind::Elbow,
            storey_id: Some("storey:3".into()),
            port_ref: None,
            fitting_instance_id: None,
            meta: None,
        }),
        item(Intent::CreateMepNode {
            id: Some("mnode:3_tee".into()),
            system_id: "sys:hvac".into(),
            name: "Отвод П1 Э3".into(),
            position: [13.5, 6.0, 7.6],
            kind: MepNodeKind::Elbow,
            storey_id: Some("storey:3".into()),
            port_ref: None,
            fitting_instance_id: None,
            meta: None,
        }),
        item(Intent::CreateMepNode {
            id: Some("mnode:3_end".into()),
            system_id: "sys:hvac".into(),
            name: "Диффузор П1 Э3".into(),
            position: [2.0, 6.0, 7.6],
            kind: MepNodeKind::Cap,
            storey_id: Some("storey:3".into()),
            port_ref: None,
            fitting_instance_id: None,
            meta: None,
        }),
        item(Intent::CreateMepSegment {
            id: Some("mseg:riser_1_3".into()),
            system_id: "sys:hvac".into(),
            name: Some("Вертикальный стояк П1".into()),
            kind: MepSegmentKind::Duct,
            type_id: "prof:duct".into(),
            start_node_id: "mnode:1_riser".into(),
            end_node_id: "mnode:3_riser".into(),
            mid_point: None,
            roll_rad: 0.0,
            insulation_thickness: None,
            hosted_in_carrier_id: None,
            meta: None,
        }),
        item(Intent::CreateMepSegment {
            id: Some("mseg:3_conn".into()),
            system_id: "sys:hvac".into(),
            name: Some("Переход из шахты Э3".into()),
            kind: MepSegmentKind::Duct,
            type_id: "prof:duct".into(),
            start_node_id: "mnode:3_riser".into(),
            end_node_id: "mnode:3_tee".into(),
            mid_point: None,
            roll_rad: 0.0,
            insulation_thickness: None,
            hosted_in_carrier_id: None,
            meta: None,
        }),
        item(Intent::CreateMepSegment {
            id: Some("mseg:3_branch".into()),
            system_id: "sys:hvac".into(),
            name: Some("Ветка ОВ-3 (пересекает К-3.1)".into()),
            kind: MepSegmentKind::Duct,
            type_id: "prof:duct".into(),
            start_node_id: "mnode:3_tee".into(),
            end_node_id: "mnode:3_end".into(),
            mid_point: None,
            roll_rad: 0.0,
            insulation_thickness: None,
            hosted_in_carrier_id: None,
            meta: None,
        }),
    ];
    apply_items(arch_model, items)
}

fn build_mr2_spacious_apartments(main_model: &BimboModel) -> Result<BimboModel, FactoryApiError> {
    let mut items = Vec::new();
    for fl in [1u8, 2u8] {
        items.push(item(Intent::UpdateWall {
            id: format!("wall:{fl}_corr_s"),
            type_id: None,
            name: None,
            curve: None,
            start: Some([0.3, 5.2]),
            end: Some([15.7, 5.2]),
            base_offset: None,
            span: None,
            height: None,
            alignment: None,
            structural: None,
            room_bounding: None,
            join_policy: None,
            slant_rad: None,
            meta: None,
        }));
        items.push(item(Intent::UpdateWall {
            id: format!("wall:{fl}_apt_div_s"),
            type_id: None,
            name: Some(format!("Смещённая перегородка (юг) Э{fl}")),
            curve: None,
            start: Some([10.5, 0.3]),
            end: Some([10.5, 5.12]),
            base_offset: None,
            span: None,
            height: None,
            alignment: None,
            structural: None,
            room_bounding: None,
            join_policy: None,
            slant_rad: None,
            meta: None,
        }));
        items.push(item(Intent::UpdateSpace {
            id: format!("space:{fl}_corridor"),
            name: None,
            function: None,
            number: None,
            geometry: Some(rect_region(0.35, 5.35, 15.65, 6.85)),
            base_offset: None,
            height: None,
            unheated: None,
            meta: None,
        }));
        items.push(item(Intent::UpdateSpace {
            id: format!("space:{fl}_living_sw"),
            name: Some(format!("Увеличенная гостиная ЮЗ Э{fl}")),
            function: None,
            number: None,
            geometry: Some(rect_region(0.35, 0.35, 10.35, 5.05)),
            base_offset: None,
            height: None,
            unheated: None,
            meta: None,
        }));
        items.push(item(Intent::UpdateSpace {
            id: format!("space:{fl}_bedroom_se"),
            name: Some(format!("Компактная спальня ЮВ Э{fl}")),
            function: None,
            number: None,
            geometry: Some(rect_region(10.65, 0.35, 15.65, 5.05)),
            base_offset: None,
            height: None,
            unheated: None,
            meta: None,
        }));
        items.push(item(Intent::CreateOpening {
            id: Some(format!("open:{fl}_w_pan")),
            host_id: Some(format!("wall:{fl}_s")),
            wall_id: None,
            name: format!("Панорамное окно Э{fl}"),
            kind: OpeningKind::Window,
            type_id: Some("otype:win".into()),
            placement: None,
            offset_along_axis: Some(8.9),
            sill_height: Some(0.5),
            width: Some(2.0),
            height: Some(1.9),
            flip_facing: false,
            flip_hand: false,
            meta: None,
        }));
    }
    apply_items(main_model, items)
}

pub fn seed_demo_repo(
    state: &FactoryState,
    reset: bool,
) -> Result<DemoSeedResult, FactoryApiError> {
    state.ensure_default_library_seeded()?;

    let existing = {
        let vcs = state.lock_vcs()?;
        vcs.get_repo_by_slug("jk-rechnoy").ok()
    };

    if let Some(repo) = existing {
        if !reset {
            let branches: Vec<String> = state
                .lock_vcs()?
                .list_branches(&repo.id)?
                .into_iter()
                .map(|b| b.name)
                .collect();
            let mr_numbers: Vec<u64> = state
                .lock_vcs()?
                .list_mrs(&repo.id)?
                .into_iter()
                .map(|m| m.number)
                .collect();
            return Ok(DemoSeedResult {
                repo,
                branches,
                mr_numbers,
                message: "Демо-репозиторий 'jk-rechnoy' уже инициализирован.".to_owned(),
            });
        }
        let ws_ids = state.lock_vcs()?.delete_repo_by_slug("jk-rechnoy")?;
        state.invalidate_repo_caches(&repo.id);
        for ws in ws_ids {
            let _ = state.engine.delete_document(&ws);
        }
    }

    let main_model = build_main_model()?;
    let (repo, main_branch, main_commit) = state.lock_vcs()?.create_repo(
        "jk-rechnoy",
        "ЖК Речной — Секция 1",
        "Типовая жилая секция: корпоративный стандарт планировок, 3D BVH-контроль ОВ и ТЭП.",
        &main_model,
        "architect-core",
        ActorType::Human,
        Some("Базовая 2-этажная секция ЖК Речной (соответствует стандарту)"),
    )?;
    let mut std_cfg = StandardsConfig::default();
    std_cfg.norms.block_on_regressions = false;
    state.lock_vcs()?.put_standards(&repo.id, &std_cfg)?;
    state.sync_workspace_to_model(&main_branch.workspace_doc_id, &main_model, "architect-core")?;
    state.build_and_store_artifacts(
        &repo.id,
        &repo.slug,
        &main_commit.hash,
        Some(&main_branch.name),
        None,
        None,
        &main_model,
        "demo-seed",
    )?;

    // Branch 1: feat/level3-and-mep (has deliberate standards + MEP clash blockers -> auto-fixable!)
    let b1 = state
        .lock_vcs()?
        .create_branch(&repo, "feat/level3-and-mep", Some("main"))?;
    let mr1_arch = build_mr1_level3_arch(&main_model)?;
    let c1_arch = state.lock_vcs()?.commit_model(
        &repo.id,
        vec![main_commit.hash.clone()],
        &mr1_arch,
        "architect-anna",
        ActorType::Human,
        "feat: надстройка 3-го этажа и планировка помещений",
        Some("CreateStorey(3), CreateSlab, CreateWall x4, CreateColumn, CreateSpace x3"),
    )?;
    let mr1_mep = build_mr1_level3_mep(&mr1_arch)?;
    let c1_mep = state.lock_vcs()?.commit_model(
        &repo.id,
        vec![c1_arch.hash.clone()],
        &mr1_mep,
        "mep-agent-v1",
        ActorType::AiAgent,
        "feat(mep): трассировка приточной вентиляции на 3-й этаж",
        Some("CreateMepNode x3, CreateMepSegment x3"),
    )?;
    state
        .lock_vcs()?
        .update_branch_head(&repo.id, &b1.name, &c1_mep.hash)?;
    state.sync_workspace_to_model(&b1.workspace_doc_id, &mr1_mep, "mep-agent-v1")?;

    let mr1: MergeRequestRecord = state.lock_vcs()?.create_mr(
        &repo.id,
        "Добавить 3-й этаж и ветку ОВ в секцию 1",
        "Надстройка 3-го этажа, разводка приточной вентиляции от вентшахты и нарезка помещений.\n\nБоты проверяют высоту этажа, ширину коридора, площади комнат и 3D-коллизии с каркасом.",
        &b1.name,
        "main",
        "architect-anna",
    )?;
    state.run_and_store_gates_for_mr(&repo.id, mr1.number)?;
    state.lock_vcs()?.create_thread(
        &mr1.id,
        ReviewSource::Human,
        ReviewSeverity::Info,
        "Комментарий ГИПа по гостиной 301",
        None,
        &ReviewAnchor {
            entity_ids: vec!["space:3_living".into()],
            point: Some([4.3, 2.5, 7.15]),
            storey_id: Some("storey:3".into()),
        },
        "gip-sergey",
        ActorType::Human,
        "После исправления высоты этажа и обхода колонны К-3.1 можно мержить в main.",
        None,
        None,
    )?;

    // Branch 2: opt/spacious-apartments (clean green MR, orthogonal to MR #1!)
    let b2 = state
        .lock_vcs()?
        .create_branch(&repo, "opt/spacious-apartments", Some("main"))?;
    let mr2_model = build_mr2_spacious_apartments(&main_model)?;
    let c2 = state.lock_vcs()?.commit_model(
        &repo.id,
        vec![main_commit.hash],
        &mr2_model,
        "generative-agent",
        ActorType::Pipeline,
        "opt: вариант планировки Б — расширенные гостиные и панорамные окна",
        Some("UpdateWall x2, UpdateSpace x4, CreateOpening x2"),
    )?;
    state
        .lock_vcs()?
        .update_branch_head(&repo.id, &b2.name, &c2.hash)?;
    state.sync_workspace_to_model(&b2.workspace_doc_id, &mr2_model, "generative-agent")?;

    let mr2 = state.lock_vcs()?.create_mr(
        &repo.id,
        "Вариант Б: расширенные гостиные (+панорамное остекление)",
        "Сгенерированный продуктовый вариант планировки 1–2 этажей со смещением межкомнатной перегородки.",
        &b2.name,
        "main",
        "generative-agent",
    )?;
    state.run_and_store_gates_for_mr(&repo.id, mr2.number)?;

    Ok(DemoSeedResult {
        repo,
        branches: vec![main_branch.name, b1.name, b2.name],
        mr_numbers: vec![mr1.number, mr2.number],
        message: "Демо-репозиторий 'ЖК Речной — Секция 1' успешно создан (2 открытых MR)."
            .to_owned(),
    })
}

/// Open a saved design for review. Reopening the example preserves edits and discussions.
pub fn seed_plumbing_demo(state: &FactoryState) -> Result<DemoSeedResult, FactoryApiError> {
    use factory_vcs::VcsError;
    const SLUG: &str = "swiss-dwellings-plumbing";
    let existing = state.lock_vcs()?.get_repo_by_slug(SLUG);
    match existing {
        Ok(repo) => {
            let vcs = state.lock_vcs()?;
            return Ok(DemoSeedResult {
                branches: vcs
                    .list_branches(&repo.id)?
                    .into_iter()
                    .map(|b| b.name)
                    .collect(),
                mr_numbers: vcs
                    .list_mrs(&repo.id)?
                    .into_iter()
                    .map(|m| m.number)
                    .collect(),
                repo,
                message: "Opened Swiss Dwellings.".into(),
            });
        }
        Err(VcsError::NotFound(_)) => {}
        Err(e) => return Err(e.into()),
    }

    let base: BimboModel = serde_json::from_str(include_str!(
        "../../../examples/swiss-dwellings/18565.bim.json"
    ))
    .map_err(VcsError::from)?;
    let changes: std::collections::BTreeMap<_, std::sync::Arc<bimbo_schema::Entity>> =
        serde_json::from_str(include_str!(
            "../../../examples/swiss-dwellings/plumbing.json"
        ))
        .map_err(VcsError::from)?;
    let mut proposal = base.clone();
    proposal.entities.extend(changes);
    validate_model(&base).map_err(VcsError::Validation)?;
    validate_model(&proposal).map_err(VcsError::Validation)?;

    let (repo, main, initial) = state.lock_vcs()?.create_repo(
        SLUG, "Swiss Dwellings · 18565",
        "Water supply and drainage study. Building adapted from Swiss Dwellings v3.0.0 by Matthias Standfest et al. (CC BY 4.0, doi:10.5281/zenodo.7788422).",
        &base, "model-import", ActorType::Human, Some("Import the 22-level building from Swiss Dwellings"),
    )?;
    state.sync_workspace_to_model(&main.workspace_doc_id, &base, "model-import")?;
    let branch =
        state
            .lock_vcs()?
            .create_branch(&repo, "design/water-and-drainage", Some(&main.name))?;
    let commit = state.lock_vcs()?.commit_model(
        &repo.id,
        vec![initial.hash],
        &proposal,
        "plumbing-agent",
        ActorType::AiAgent,
        "Route water supply, hot water returns and drainage in two pressure zones",
        None,
    )?;
    state
        .lock_vcs()?
        .update_branch_head(&repo.id, &branch.name, &commit.hash)?;
    state.sync_workspace_to_model(&branch.workspace_doc_id, &proposal, "plumbing-agent")?;
    let mr = state.lock_vcs()?.create_mr(
        &repo.id, "Water supply and drainage",
        "Review the risers serving floors 1–10 and 11–21. Check where the pipes pass through walls and slabs and how the two plant rooms fit in the basement. This is a routing study. Hydraulic sizing and final connections inside apartments remain open.",
        &branch.name, &main.name, "plumbing-agent",
    )?;
    Ok(DemoSeedResult {
        repo,
        branches: vec![main.name, branch.name],
        mr_numbers: vec![mr.number],
        message: "Loaded Swiss Dwellings.".into(),
    })
}
