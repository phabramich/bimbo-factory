use std::collections::BTreeMap;

use bimbo_schema::{
    Aabb3, ComponentCategory, ConnectorDef, ConnectorSpecs, FlowDirection, HostingMode,
    MaterialCategory, MepDomain, Profile2, ShapeAsset, SolidPrim,
};
use serde_json::{json, Value};

use crate::error::VcsError;
use crate::model::{
    EvaluatedFamily, FamilyKind, FamilyParamDef, FamilyParamType, FamilyRecord, LibraryMaterialSpec,
};

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn static_ahu_shape_and_connectors() -> (ShapeAsset, Vec<ConnectorDef>, Vec<LibraryMaterialSpec>) {
    let materials = vec![
        LibraryMaterialSpec {
            id: "mat:lib_steel_panel".to_owned(),
            name: "Сталь корпусная (библиотека)".to_owned(),
            category: MaterialCategory::Steel,
            color: "#546E7A".to_owned(),
            opacity: 1.0,
        },
        LibraryMaterialSpec {
            id: "mat:lib_anthracite".to_owned(),
            name: "Сталь антрацит (библиотека)".to_owned(),
            category: MaterialCategory::Steel,
            color: "#263238".to_owned(),
            opacity: 1.0,
        },
        LibraryMaterialSpec {
            id: "mat:lib_accent_blue".to_owned(),
            name: "Панель автоматики синяя (библиотека)".to_owned(),
            category: MaterialCategory::Finish,
            color: "#1E88E5".to_owned(),
            opacity: 1.0,
        },
        LibraryMaterialSpec {
            id: "mat:lib_galvanized".to_owned(),
            name: "Оцинкованная сталь (библиотека)".to_owned(),
            category: MaterialCategory::Aluminum,
            color: "#90A4AE".to_owned(),
            opacity: 1.0,
        },
    ];

    let items = vec![
        // 4 vibration isolation feet
        SolidPrim::Box {
            min: [-0.56, -0.31, 0.0],
            max: [-0.46, -0.21, 0.05],
            material_id: Some("mat:lib_anthracite".to_owned()),
        },
        SolidPrim::Box {
            min: [0.46, -0.31, 0.0],
            max: [0.56, -0.21, 0.05],
            material_id: Some("mat:lib_anthracite".to_owned()),
        },
        SolidPrim::Box {
            min: [-0.56, 0.21, 0.0],
            max: [-0.46, 0.31, 0.05],
            material_id: Some("mat:lib_anthracite".to_owned()),
        },
        SolidPrim::Box {
            min: [0.46, 0.21, 0.0],
            max: [0.56, 0.31, 0.05],
            material_id: Some("mat:lib_anthracite".to_owned()),
        },
        // Main insulated casing
        SolidPrim::Box {
            min: [-0.60, -0.35, 0.05],
            max: [0.60, 0.35, 0.60],
            material_id: Some("mat:lib_steel_panel".to_owned()),
        },
        // Front service hatch
        SolidPrim::Box {
            min: [-0.48, -0.37, 0.12],
            max: [0.24, -0.35, 0.53],
            material_id: Some("mat:lib_anthracite".to_owned()),
        },
        // Control & automation panel
        SolidPrim::Box {
            min: [0.30, -0.38, 0.16],
            max: [0.54, -0.35, 0.50],
            material_id: Some("mat:lib_accent_blue".to_owned()),
        },
        // Supply & Return circular duct spigots
        SolidPrim::Cylinder {
            base: [-0.32, 0.0, 0.60],
            radius: 0.10,
            height: 0.14,
            axis: [0.0, 0.0, 1.0],
            material_id: Some("mat:lib_galvanized".to_owned()),
        },
        SolidPrim::Cylinder {
            base: [0.32, 0.0, 0.60],
            radius: 0.10,
            height: 0.14,
            axis: [0.0, 0.0, 1.0],
            material_id: Some("mat:lib_galvanized".to_owned()),
        },
    ];

    let connectors = vec![
        ConnectorDef {
            id: "supply_out".to_owned(),
            position: [-0.32, 0.0, 0.74],
            direction: [0.0, 0.0, 1.0],
            domain: MepDomain::HvacSupply,
            flow: FlowDirection::Out,
            profile: Profile2::Circle { radius: 0.10 },
            rated_specs: Some(ConnectorSpecs::Fluid {
                design_flow_m3s: Some(0.222),
                nominal_pressure_pa: Some(250.0),
            }),
        },
        ConnectorDef {
            id: "return_in".to_owned(),
            position: [0.32, 0.0, 0.74],
            direction: [0.0, 0.0, 1.0],
            domain: MepDomain::HvacReturn,
            flow: FlowDirection::In,
            profile: Profile2::Circle { radius: 0.10 },
            rated_specs: Some(ConnectorSpecs::Fluid {
                design_flow_m3s: Some(0.222),
                nominal_pressure_pa: Some(200.0),
            }),
        },
    ];

    (ShapeAsset::Primitives { items }, connectors, materials)
}

pub fn default_family_records() -> Vec<FamilyRecord> {
    let (ahu_shape, ahu_connectors, ahu_materials) = static_ahu_shape_and_connectors();
    let ahu_def = json!({
        "shape": ahu_shape,
        "connectors": ahu_connectors,
        "requiredMaterials": ahu_materials,
    });

    let ahu = FamilyRecord {
        id: "fam:hvac-ahu-compact".to_owned(),
        slug: "hvac-ahu-compact".to_owned(),
        name: "Приточно-вытяжная установка ПВУ-800 (Рекуператор)".to_owned(),
        description: "Фиксированное корпоративное MEP-семейство приточно-вытяжной установки производительностью 800 м³/ч с виброопорами, шкафом автоматики и двумя патрубками Ø200 мм.".to_owned(),
        category: ComponentCategory::HvacEquipment,
        hosting: HostingMode::Floor,
        kind: FamilyKind::Static,
        version: "1.2.0".to_owned(),
        ifc_class_hint: Some("IFCUNITARYEQUIPMENT".to_owned()),
        tags: vec![
            "mep".to_owned(),
            "hvac".to_owned(),
            "equipment".to_owned(),
            "ahu".to_owned(),
            "static".to_owned(),
        ],
        asset_sha256: None,
        params_schema: Vec::new(),
        definition: ahu_def,
        created_by: "bim-standards-lib".to_owned(),
        created_at_ms: 0,
        updated_at_ms: 0,
    };

    let kitchen = FamilyRecord {
        id: "fam:param-kitchen-module".to_owned(),
        slug: "param-kitchen-module".to_owned(),
        name: "Параметрический кухонный модуль (Кухня-линия)".to_owned(),
        description: "Параметрическое архитектурно-технологическое семейство линейного кухонного гарнитура с настройкой ширины, глубины, высоты столешницы, числа секций, верхних шкафов и мокрой зоны с коннекторами ХВС/К1.".to_owned(),
        category: ComponentCategory::Casework,
        hosting: HostingMode::Floor,
        kind: FamilyKind::Parametric,
        version: "2.0.0".to_owned(),
        ifc_class_hint: Some("IFCFURNITURE".to_owned()),
        tags: vec![
            "architecture".to_owned(),
            "interior".to_owned(),
            "kitchen".to_owned(),
            "parametric".to_owned(),
        ],
        asset_sha256: None,
        params_schema: vec![
            FamilyParamDef {
                key: "widthM".to_owned(),
                label: "Общая длина гарнитура".to_owned(),
                param_type: FamilyParamType::Number,
                unit: Some("м".to_owned()),
                min: Some(1.2),
                max: Some(4.8),
                step: Some(0.3),
                default_value: json!(2.4),
                description: "Линейный габарит кухонной линии вдоль стены (1.2 – 4.8 м)".to_owned(),
            },
            FamilyParamDef {
                key: "depthM".to_owned(),
                label: "Глубина столешницы".to_owned(),
                param_type: FamilyParamType::Number,
                unit: Some("м".to_owned()),
                min: Some(0.55),
                max: Some(0.80),
                step: Some(0.05),
                default_value: json!(0.60),
                description: "Глубина нижних тумб и столешницы (0.55 – 0.80 м)".to_owned(),
            },
            FamilyParamDef {
                key: "counterHeightM".to_owned(),
                label: "Высота столешницы".to_owned(),
                param_type: FamilyParamType::Number,
                unit: Some("м".to_owned()),
                min: Some(0.80),
                max: Some(0.95),
                step: Some(0.05),
                default_value: json!(0.85),
                description: "Эргономическая отметка верха столешницы (0.80 – 0.95 м)".to_owned(),
            },
            FamilyParamDef {
                key: "sections".to_owned(),
                label: "Количество секций".to_owned(),
                param_type: FamilyParamType::Integer,
                unit: Some("шт".to_owned()),
                min: Some(2.0),
                max: Some(8.0),
                step: Some(1.0),
                default_value: json!(4),
                description: "Число модульных тумб/шкафов по ширине (2 – 8)".to_owned(),
            },
            FamilyParamDef {
                key: "includeUpperCabinets".to_owned(),
                label: "Верхние навесные шкафы".to_owned(),
                param_type: FamilyParamType::Boolean,
                unit: None,
                min: None,
                max: None,
                step: None,
                default_value: json!(true),
                description: "Добавлять верхний ярус навесных шкафов".to_owned(),
            },
            FamilyParamDef {
                key: "includeSinkZone".to_owned(),
                label: "Зона мойки + коннекторы ВК".to_owned(),
                param_type: FamilyParamType::Boolean,
                unit: None,
                min: None,
                max: None,
                step: None,
                default_value: json!(true),
                description: "Включить чашу мойки, смеситель и точки подключения ХВС и канализации".to_owned(),
            },
        ],
        definition: json!({
            "generator": "kitchen_module_v1",
        }),
        created_by: "bim-standards-lib".to_owned(),
        created_at_ms: 0,
        updated_at_ms: 0,
    };

    vec![ahu, kitchen]
}

fn find_param_def<'a>(schema: &'a [FamilyParamDef], key: &str) -> Option<&'a FamilyParamDef> {
    schema.iter().find(|p| p.key == key)
}

fn resolve_number_param(
    def: &FamilyParamDef,
    raw: &BTreeMap<String, Value>,
) -> Result<f64, VcsError> {
    let val = raw.get(&def.key).unwrap_or(&def.default_value);
    let num = val.as_f64().ok_or_else(|| {
        VcsError::InvalidArgument(format!("parameter '{}' must be a finite number", def.key))
    })?;
    if !num.is_finite() {
        return Err(VcsError::InvalidArgument(format!(
            "parameter '{}' must be finite",
            def.key
        )));
    }
    if let Some(min) = def.min {
        if num < min - 1e-9 {
            return Err(VcsError::InvalidArgument(format!(
                "parameter '{}' ({num}) is below minimum {min}",
                def.key
            )));
        }
    }
    if let Some(max) = def.max {
        if num > max + 1e-9 {
            return Err(VcsError::InvalidArgument(format!(
                "parameter '{}' ({num}) exceeds maximum {max}",
                def.key
            )));
        }
    }
    Ok(num)
}

fn resolve_integer_param(
    def: &FamilyParamDef,
    raw: &BTreeMap<String, Value>,
) -> Result<i64, VcsError> {
    let val = raw.get(&def.key).unwrap_or(&def.default_value);
    let num = if let Some(i) = val.as_i64() {
        i
    } else if let Some(f) = val.as_f64() {
        if !f.is_finite() || (f.fract().abs() > 1e-6) {
            return Err(VcsError::InvalidArgument(format!(
                "parameter '{}' must be an integer",
                def.key
            )));
        }
        f.round() as i64
    } else {
        return Err(VcsError::InvalidArgument(format!(
            "parameter '{}' must be an integer",
            def.key
        )));
    };
    let as_f = num as f64;
    if let Some(min) = def.min {
        if as_f < min - 1e-9 {
            return Err(VcsError::InvalidArgument(format!(
                "parameter '{}' ({num}) is below minimum {min}",
                def.key
            )));
        }
    }
    if let Some(max) = def.max {
        if as_f > max + 1e-9 {
            return Err(VcsError::InvalidArgument(format!(
                "parameter '{}' ({num}) exceeds maximum {max}",
                def.key
            )));
        }
    }
    Ok(num)
}

fn resolve_bool_param(
    def: &FamilyParamDef,
    raw: &BTreeMap<String, Value>,
) -> Result<bool, VcsError> {
    let val = raw.get(&def.key).unwrap_or(&def.default_value);
    val.as_bool().ok_or_else(|| {
        VcsError::InvalidArgument(format!("parameter '{}' must be a boolean", def.key))
    })
}

fn kitchen_materials() -> Vec<LibraryMaterialSpec> {
    vec![
        LibraryMaterialSpec {
            id: "mat:lib_anthracite".to_owned(),
            name: "Сталь антрацит (библиотека)".to_owned(),
            category: MaterialCategory::Steel,
            color: "#263238".to_owned(),
            opacity: 1.0,
        },
        LibraryMaterialSpec {
            id: "mat:lib_oak".to_owned(),
            name: "Дуб натуральный (библиотека)".to_owned(),
            category: MaterialCategory::Timber,
            color: "#C89D70".to_owned(),
            opacity: 1.0,
        },
        LibraryMaterialSpec {
            id: "mat:lib_quartz_white".to_owned(),
            name: "Кварц матовый белый (библиотека)".to_owned(),
            category: MaterialCategory::Finish,
            color: "#ECEFF1".to_owned(),
            opacity: 1.0,
        },
        LibraryMaterialSpec {
            id: "mat:lib_galvanized".to_owned(),
            name: "Оцинкованная сталь (библиотека)".to_owned(),
            category: MaterialCategory::Aluminum,
            color: "#90A4AE".to_owned(),
            opacity: 1.0,
        },
    ]
}

fn evaluate_kitchen_parametric(
    family: &FamilyRecord,
    raw_params: &BTreeMap<String, Value>,
) -> Result<EvaluatedFamily, VcsError> {
    let width_def = find_param_def(&family.params_schema, "widthM")
        .ok_or_else(|| VcsError::Storage("missing widthM schema param".to_owned()))?;
    let depth_def = find_param_def(&family.params_schema, "depthM")
        .ok_or_else(|| VcsError::Storage("missing depthM schema param".to_owned()))?;
    let height_def = find_param_def(&family.params_schema, "counterHeightM")
        .ok_or_else(|| VcsError::Storage("missing counterHeightM schema param".to_owned()))?;
    let sections_def = find_param_def(&family.params_schema, "sections")
        .ok_or_else(|| VcsError::Storage("missing sections schema param".to_owned()))?;
    let upper_def = find_param_def(&family.params_schema, "includeUpperCabinets")
        .ok_or_else(|| VcsError::Storage("missing includeUpperCabinets param".to_owned()))?;
    let sink_def = find_param_def(&family.params_schema, "includeSinkZone")
        .ok_or_else(|| VcsError::Storage("missing includeSinkZone param".to_owned()))?;

    let width = resolve_number_param(width_def, raw_params)?;
    let depth = resolve_number_param(depth_def, raw_params)?;
    let counter_h = resolve_number_param(height_def, raw_params)?;
    let sections = resolve_integer_param(sections_def, raw_params)?;
    let include_upper = resolve_bool_param(upper_def, raw_params)?;
    let include_sink = resolve_bool_param(sink_def, raw_params)?;

    let mut resolved_params = BTreeMap::new();
    resolved_params.insert("widthM".to_owned(), json!(width));
    resolved_params.insert("depthM".to_owned(), json!(depth));
    resolved_params.insert("counterHeightM".to_owned(), json!(counter_h));
    resolved_params.insert("sections".to_owned(), json!(sections));
    resolved_params.insert("includeUpperCabinets".to_owned(), json!(include_upper));
    resolved_params.insert("includeSinkZone".to_owned(), json!(include_sink));

    let half_w = 0.5 * width;
    let plinth_h = 0.10;
    let counter_t = 0.04;
    let gap = 0.008;
    let sec_f = sections as f64;
    let mod_w = (width - gap * (sec_f - 1.0)) / sec_f;
    if mod_w <= 0.05 {
        return Err(VcsError::InvalidArgument(
            "too many sections for the selected widthM".to_owned(),
        ));
    }

    let mut items = Vec::new();
    // Recessed plinth
    items.push(SolidPrim::Box {
        min: [-half_w + 0.02, 0.0, 0.0],
        max: [half_w - 0.02, (depth - 0.06).max(0.10), plinth_h],
        material_id: Some("mat:lib_anthracite".to_owned()),
    });

    // Base cabinet modules + handles
    let cabinet_top = (counter_h - counter_t).max(plinth_h + 0.15);
    for i in 0..sections {
        let x0 = -half_w + (i as f64) * (mod_w + gap);
        let x1 = x0 + mod_w;
        items.push(SolidPrim::Box {
            min: [x0, 0.0, plinth_h],
            max: [x1, depth - 0.02, cabinet_top],
            material_id: Some("mat:lib_oak".to_owned()),
        });
        let handle_pad = (mod_w * 0.25).min(0.12);
        items.push(SolidPrim::Box {
            min: [x0 + handle_pad, depth - 0.02, cabinet_top - 0.08],
            max: [x1 - handle_pad, depth, cabinet_top - 0.05],
            material_id: Some("mat:lib_anthracite".to_owned()),
        });
    }

    // Continuous countertop + backsplash strip
    items.push(SolidPrim::Box {
        min: [-half_w, 0.0, cabinet_top],
        max: [half_w, depth, counter_h],
        material_id: Some("mat:lib_quartz_white".to_owned()),
    });
    items.push(SolidPrim::Box {
        min: [-half_w, 0.0, counter_h],
        max: [half_w, 0.02, counter_h + 0.06],
        material_id: Some("mat:lib_quartz_white".to_owned()),
    });

    let mut connectors = Vec::new();
    if include_sink {
        // Sink module positioned near section 0
        let sink_cx = -half_w + 0.5 * mod_w;
        let sink_hw = (mod_w * 0.36).min(0.28);
        let sink_y0 = (0.12_f64).min(depth * 0.25);
        let sink_y1 = (depth - 0.08).max(sink_y0 + 0.20);
        items.push(SolidPrim::Box {
            min: [sink_cx - sink_hw, sink_y0, counter_h],
            max: [sink_cx + sink_hw, sink_y1, counter_h + 0.025],
            material_id: Some("mat:lib_galvanized".to_owned()),
        });
        // Faucet stem & spout
        let tap_y = (sink_y0 - 0.03).max(0.04);
        items.push(SolidPrim::Cylinder {
            base: [sink_cx, tap_y, counter_h],
            radius: 0.018,
            height: 0.24,
            axis: [0.0, 0.0, 1.0],
            material_id: Some("mat:lib_galvanized".to_owned()),
        });
        items.push(SolidPrim::Box {
            min: [sink_cx - 0.015, tap_y, counter_h + 0.20],
            max: [sink_cx + 0.015, tap_y + 0.16, counter_h + 0.23],
            material_id: Some("mat:lib_galvanized".to_owned()),
        });

        connectors.push(ConnectorDef {
            id: "cold_water_in".to_owned(),
            position: [round3(sink_cx - 0.08), 0.04, round3(counter_h * 0.45)],
            direction: [0.0, -1.0, 0.0],
            domain: MepDomain::ColdWater,
            flow: FlowDirection::In,
            profile: Profile2::Pipe {
                outer_diameter: 0.02,
                wall_thickness: 0.002,
            },
            rated_specs: None,
        });
        connectors.push(ConnectorDef {
            id: "drain_out".to_owned(),
            position: [round3(sink_cx + 0.08), 0.04, round3(counter_h * 0.35)],
            direction: [0.0, -1.0, 0.0],
            domain: MepDomain::Sewage,
            flow: FlowDirection::Out,
            profile: Profile2::Pipe {
                outer_diameter: 0.05,
                wall_thickness: 0.003,
            },
            rated_specs: None,
        });
    }

    if include_upper {
        let up_z0 = counter_h + 0.60;
        let up_z1 = up_z0 + 0.72;
        let up_depth = (depth * 0.56).clamp(0.28, 0.38);
        for i in 0..sections {
            let x0 = -half_w + (i as f64) * (mod_w + gap);
            let x1 = x0 + mod_w;
            items.push(SolidPrim::Box {
                min: [x0, 0.0, up_z0],
                max: [x1, up_depth, up_z1],
                material_id: Some("mat:lib_quartz_white".to_owned()),
            });
        }
    }

    let prim_count = items.len();
    let conn_count = connectors.len();
    let shape = ShapeAsset::Primitives { items };
    let bbox = shape.local_aabb().unwrap_or(Aabb3 {
        min: [-half_w, 0.0, 0.0],
        max: [half_w, depth, counter_h],
    });

    let type_name = format!(
        "Кухня-линия {:.1}м ({} секц.{})",
        width,
        sections,
        if include_upper {
            ", верх+низ"
        } else {
            ", низ"
        }
    );

    let mut metrics = BTreeMap::new();
    metrics.insert("widthM".to_owned(), json!(round3(width)));
    metrics.insert("depthM".to_owned(), json!(round3(depth)));
    metrics.insert(
        "heightM".to_owned(),
        json!(round3(bbox.max[2] - bbox.min[2])),
    );
    metrics.insert("moduleWidthM".to_owned(), json!(round3(mod_w)));
    metrics.insert("countertopAreaM2".to_owned(), json!(round3(width * depth)));
    metrics.insert("primCount".to_owned(), json!(prim_count));
    metrics.insert("connectorCount".to_owned(), json!(conn_count));

    Ok(EvaluatedFamily {
        family_id: family.id.clone(),
        family_slug: family.slug.clone(),
        type_id: String::new(),
        type_name,
        category: family.category,
        hosting: family.hosting,
        ifc_class_hint: family.ifc_class_hint.clone(),
        shape,
        connectors,
        required_materials: kitchen_materials(),
        resolved_params,
        bbox,
        metrics,
    })
}

pub fn evaluate_family(
    family: &FamilyRecord,
    raw_params: &BTreeMap<String, Value>,
) -> Result<EvaluatedFamily, VcsError> {
    if let Some(key) = raw_params
        .keys()
        .find(|key| !family.params_schema.iter().any(|d| &d.key == *key))
    {
        return Err(VcsError::InvalidArgument(format!(
            "Unknown parameter '{key}'"
        )));
    }
    let mut result = evaluate_definition(family, raw_params)?;
    // Include the complete evaluated geometry. Millimetre variants used to
    // collide because the human-readable ID rounded dimensions to centimetres.
    let key = bimbo_engine::fingerprint_value(&json!([
        family.id,
        family.version,
        result.resolved_params,
        result.shape,
        result.connectors
    ]));
    result.type_id = format!("famtype:{}_{}", family.slug, &key[..24]);
    Ok(result)
}

fn eval_template_expr(expr: &Value, params: &BTreeMap<String, Value>) -> Result<f64, VcsError> {
    if let Some(n) = expr.as_f64() {
        return Ok(n);
    }
    let Some(obj) = expr.as_object() else {
        return Err(VcsError::InvalidArgument(format!(
            "invalid template expression: {expr}"
        )));
    };
    if let Some(param) = obj.get("param").and_then(|v| v.as_str()) {
        return params
            .get(param)
            .and_then(|v| v.as_f64())
            .ok_or_else(|| VcsError::InvalidArgument(format!("missing numeric param '{param}'")));
    }
    if let Some(lin) = obj.get("linear").and_then(|v| v.as_object()) {
        let p = lin
            .get("param")
            .and_then(|v| v.as_str())
            .ok_or_else(|| VcsError::InvalidArgument("linear missing param".to_owned()))?;
        let base = params
            .get(p)
            .and_then(|v| v.as_f64())
            .ok_or_else(|| VcsError::InvalidArgument(format!("missing numeric param '{p}'")))?;
        let scale = lin.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let offset = lin.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.0);
        return Ok(base * scale + offset);
    }
    if let Some(arr) = obj.get("add").and_then(|v| v.as_array()) {
        let mut sum = 0.0;
        for item in arr {
            sum += eval_template_expr(item, params)?;
        }
        return Ok(sum);
    }
    if let Some(arr) = obj.get("mul").and_then(|v| v.as_array()) {
        let mut prod = 1.0;
        for item in arr {
            prod *= eval_template_expr(item, params)?;
        }
        return Ok(prod);
    }
    if let Some(clamp) = obj.get("clamp").and_then(|v| v.as_object()) {
        let inner = clamp
            .get("expr")
            .ok_or_else(|| VcsError::InvalidArgument("clamp missing expr".to_owned()))?;
        let v = eval_template_expr(inner, params)?;
        let lo = clamp
            .get("min")
            .and_then(|x| x.as_f64())
            .unwrap_or(f64::NEG_INFINITY);
        let hi = clamp
            .get("max")
            .and_then(|x| x.as_f64())
            .unwrap_or(f64::INFINITY);
        return Ok(v.clamp(lo, hi));
    }
    Err(VcsError::InvalidArgument(format!(
        "unsupported template expression: {expr}"
    )))
}

fn eval_template_vec3(val: &Value, params: &BTreeMap<String, Value>) -> Result<[f64; 3], VcsError> {
    let arr = val
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| VcsError::InvalidArgument("expected 3-element array".to_owned()))?;
    Ok([
        eval_template_expr(&arr[0], params)?,
        eval_template_expr(&arr[1], params)?,
        eval_template_expr(&arr[2], params)?,
    ])
}

fn evaluate_template_parametric(
    family: &FamilyRecord,
    raw_params: &BTreeMap<String, Value>,
) -> Result<EvaluatedFamily, VcsError> {
    let mut resolved_params = BTreeMap::new();
    for def in &family.params_schema {
        match def.param_type {
            FamilyParamType::Number => {
                resolved_params.insert(
                    def.key.clone(),
                    json!(resolve_number_param(def, raw_params)?),
                );
            }
            FamilyParamType::Integer => {
                resolved_params.insert(
                    def.key.clone(),
                    json!(resolve_integer_param(def, raw_params)?),
                );
            }
            FamilyParamType::Boolean => {
                resolved_params
                    .insert(def.key.clone(), json!(resolve_bool_param(def, raw_params)?));
            }
        }
    }

    let tmpl = family
        .definition
        .get("template")
        .and_then(|v| v.as_object())
        .ok_or_else(|| {
            VcsError::InvalidArgument("parametric_template_v1 missing 'template' object".to_owned())
        })?;
    let boxes = tmpl
        .get("boxes")
        .and_then(|v| v.as_array())
        .ok_or_else(|| VcsError::InvalidArgument("template missing 'boxes' array".to_owned()))?;
    let mut items = Vec::with_capacity(boxes.len());
    for entry in boxes {
        let Some(obj) = entry.as_object() else {
            return Err(VcsError::InvalidArgument(
                "box entry must be object".to_owned(),
            ));
        };
        if let Some(cond_key) = obj.get("when").and_then(|v| v.as_str()) {
            let active = resolved_params
                .get(cond_key)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !active {
                continue;
            }
        }
        let min_v = obj
            .get("min")
            .ok_or_else(|| VcsError::InvalidArgument("box missing min".to_owned()))?;
        let max_v = obj
            .get("max")
            .ok_or_else(|| VcsError::InvalidArgument("box missing max".to_owned()))?;
        let a = eval_template_vec3(min_v, &resolved_params)?;
        let b = eval_template_vec3(max_v, &resolved_params)?;
        let min = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
        let max = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
        let material_id = obj
            .get("materialId")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        items.push(SolidPrim::Box {
            min,
            max,
            material_id,
        });
    }
    if items.is_empty() {
        return Err(VcsError::InvalidArgument(
            "parametric_template_v1 produced zero geometry primitives".to_owned(),
        ));
    }
    let connectors: Vec<ConnectorDef> = match tmpl.get("connectors") {
        Some(v) => serde_json::from_value(v.clone())?,
        None => Vec::new(),
    };
    let required_materials: Vec<LibraryMaterialSpec> = match tmpl.get("requiredMaterials") {
        Some(v) => serde_json::from_value(v.clone())?,
        None => Vec::new(),
    };
    let shape = ShapeAsset::Primitives { items };
    let bbox = shape.local_aabb().unwrap_or(Aabb3 {
        min: [-0.5, -0.5, 0.0],
        max: [0.5, 0.5, 1.0],
    });
    let mut metrics = BTreeMap::new();
    metrics.insert(
        "widthM".to_owned(),
        json!(round3(bbox.max[0] - bbox.min[0])),
    );
    metrics.insert(
        "depthM".to_owned(),
        json!(round3(bbox.max[1] - bbox.min[1])),
    );
    metrics.insert(
        "heightM".to_owned(),
        json!(round3(bbox.max[2] - bbox.min[2])),
    );

    Ok(EvaluatedFamily {
        family_id: family.id.clone(),
        family_slug: family.slug.clone(),
        type_id: String::new(),
        type_name: family.name.clone(),
        category: family.category,
        hosting: family.hosting,
        ifc_class_hint: family.ifc_class_hint.clone(),
        shape,
        connectors,
        required_materials,
        resolved_params,
        bbox,
        metrics,
    })
}

fn evaluate_definition(
    family: &FamilyRecord,
    raw_params: &BTreeMap<String, Value>,
) -> Result<EvaluatedFamily, VcsError> {
    if family.kind == FamilyKind::Parametric {
        let gen = family
            .definition
            .get("generator")
            .and_then(|v| v.as_str())
            .unwrap_or("kitchen_module_v1");
        if gen == "kitchen_module_v1" {
            return evaluate_kitchen_parametric(family, raw_params);
        }
        if gen == "parametric_template_v1" {
            return evaluate_template_parametric(family, raw_params);
        }
        return Err(VcsError::InvalidArgument(format!(
            "unsupported parametric family generator '{gen}'"
        )));
    }

    let shape_val = family.definition.get("shape").cloned().ok_or_else(|| {
        VcsError::Storage(format!("family '{}' definition missing shape", family.id))
    })?;
    let shape: ShapeAsset = serde_json::from_value(shape_val)?;
    let connectors: Vec<ConnectorDef> = match family.definition.get("connectors") {
        Some(v) => serde_json::from_value(v.clone())?,
        None => Vec::new(),
    };
    let required_materials: Vec<LibraryMaterialSpec> =
        match family.definition.get("requiredMaterials") {
            Some(v) => serde_json::from_value(v.clone())?,
            None => Vec::new(),
        };
    let bbox = shape.local_aabb().unwrap_or(Aabb3 {
        min: [-0.5, -0.5, 0.0],
        max: [0.5, 0.5, 1.0],
    });
    let prim_count = match &shape {
        ShapeAsset::Primitives { items } => items.len(),
        _ => 1,
    };

    let mut metrics = BTreeMap::new();
    metrics.insert(
        "widthM".to_owned(),
        json!(round3(bbox.max[0] - bbox.min[0])),
    );
    metrics.insert(
        "depthM".to_owned(),
        json!(round3(bbox.max[1] - bbox.min[1])),
    );
    metrics.insert(
        "heightM".to_owned(),
        json!(round3(bbox.max[2] - bbox.min[2])),
    );
    metrics.insert("primCount".to_owned(), json!(prim_count));
    metrics.insert("connectorCount".to_owned(), json!(connectors.len()));

    Ok(EvaluatedFamily {
        family_id: family.id.clone(),
        family_slug: family.slug.clone(),
        type_id: String::new(),
        type_name: family.name.clone(),
        category: family.category,
        hosting: family.hosting,
        ifc_class_hint: family.ifc_class_hint.clone(),
        shape,
        connectors,
        required_materials,
        resolved_params: BTreeMap::new(),
        bbox,
        metrics,
    })
}
