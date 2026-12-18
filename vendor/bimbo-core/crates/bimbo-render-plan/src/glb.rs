use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::types::{RenderError, RenderMesh, RenderPlan, RenderPlanError};

const GLTF_MAGIC: &[u8; 4] = b"glTF";
const GLTF_VERSION: u32 = 2;
const CHUNK_TYPE_JSON: u32 = 0x4E4F_534A;
const CHUNK_TYPE_BIN: u32 = 0x004E_4942;

const TARGET_ARRAY_BUFFER: u32 = 34962;
const TARGET_ELEMENT_ARRAY_BUFFER: u32 = 34963;
const COMPONENT_TYPE_UNSIGNED_INT: u32 = 5125;
const COMPONENT_TYPE_FLOAT: u32 = 5126;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct MaterialKey {
    color_hex: String,
    opacity_bps: u32,
}

fn srgb_byte_to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn parse_hex_color_linear(hex: &str, opacity: f64) -> [f32; 4] {
    let trimmed = hex.trim().trim_start_matches('#');
    let bytes = trimmed.as_bytes();
    let (r, g, b, a_hex) = if bytes.len() == 6 || bytes.len() == 8 {
        let parse_pair = |idx: usize| -> Option<u8> {
            let slice = trimmed.get(idx..idx + 2)?;
            u8::from_str_radix(slice, 16).ok()
        };
        let r = parse_pair(0).unwrap_or(204);
        let g = parse_pair(2).unwrap_or(204);
        let b = parse_pair(4).unwrap_or(204);
        let a = if bytes.len() == 8 {
            parse_pair(6).map(|v| f32::from(v) / 255.0).unwrap_or(1.0)
        } else {
            1.0
        };
        (r, g, b, a)
    } else {
        (204, 204, 204, 1.0)
    };
    let op = if opacity.is_finite() {
        (opacity.clamp(0.0, 1.0) as f32) * a_hex
    } else {
        a_hex
    };
    [
        srgb_byte_to_linear(r),
        srgb_byte_to_linear(g),
        srgb_byte_to_linear(b),
        op,
    ]
}

fn z_up_to_y_up(p: [f64; 3]) -> [f32; 3] {
    [p[0] as f32, p[2] as f32, (-p[1]) as f32]
}

fn normalize_f32_3(v: [f32; 3]) -> [f32; 3] {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if len_sq > 1e-12 && len_sq.is_finite() {
        let inv = 1.0 / len_sq.sqrt();
        [v[0] * inv, v[1] * inv, v[2] * inv]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn push_f32_vec3(buf: &mut Vec<u8>, v: [f32; 3]) {
    buf.extend_from_slice(&v[0].to_le_bytes());
    buf.extend_from_slice(&v[1].to_le_bytes());
    buf.extend_from_slice(&v[2].to_le_bytes());
}

fn is_valid_mesh(mesh: &RenderMesh) -> bool {
    !mesh.positions.is_empty()
        && !mesh.indices.is_empty()
        && mesh
            .positions
            .iter()
            .all(|p| p[0].is_finite() && p[1].is_finite() && p[2].is_finite())
        && mesh
            .indices
            .iter()
            .all(|&idx| (idx as usize) < mesh.positions.len())
}

/// Export a Z-up [`RenderPlan`] to a glTF 2.0 binary (`.glb`) using Y-up coordinates `(x, z, -y)`.
pub fn export_render_plan_to_glb(plan: &RenderPlan) -> Result<Vec<u8>, RenderPlanError> {
    let mut bin_buf: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut material_cache: BTreeMap<MaterialKey, usize> = BTreeMap::new();
    let mut gltf_meshes: Vec<Value> = Vec::new();
    let mut gltf_nodes: Vec<Value> = Vec::new();
    let mut scene_nodes: Vec<usize> = Vec::new();

    for mesh in &plan.meshes {
        if !is_valid_mesh(mesh) {
            continue;
        }

        let opacity = if mesh.opacity.is_finite() {
            mesh.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mat_key = MaterialKey {
            color_hex: mesh.color.trim().to_ascii_lowercase(),
            opacity_bps: (opacity * 10_000.0).round() as u32,
        };
        let mat_idx = if let Some(&idx) = material_cache.get(&mat_key) {
            idx
        } else {
            let idx = materials.len();
            let base_color = parse_hex_color_linear(&mesh.color, opacity);
            let mut mat_json = json!({
                "name": format!("mat_{idx}"),
                "doubleSided": true,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [base_color[0], base_color[1], base_color[2], base_color[3]],
                    "metallicFactor": 0.05,
                    "roughnessFactor": 0.78
                }
            });
            if base_color[3] < 0.999 {
                if let Some(obj) = mat_json.as_object_mut() {
                    obj.insert("alphaMode".to_owned(), Value::String("BLEND".to_owned()));
                }
            }
            materials.push(mat_json);
            material_cache.insert(mat_key, idx);
            idx
        };

        // 1. Positions (VEC3 f32) in Y-up
        let pos_offset = bin_buf.len();
        let mut min_pos = [f32::INFINITY; 3];
        let mut max_pos = [f32::NEG_INFINITY; 3];
        for &p in &mesh.positions {
            let yp = z_up_to_y_up(p);
            for axis in 0..3 {
                min_pos[axis] = min_pos[axis].min(yp[axis]);
                max_pos[axis] = max_pos[axis].max(yp[axis]);
            }
            push_f32_vec3(&mut bin_buf, yp);
        }
        let pos_byte_len = bin_buf.len() - pos_offset;
        let pos_bv_idx = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": pos_offset,
            "byteLength": pos_byte_len,
            "target": TARGET_ARRAY_BUFFER
        }));
        let pos_acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": pos_bv_idx,
            "componentType": COMPONENT_TYPE_FLOAT,
            "count": mesh.positions.len(),
            "type": "VEC3",
            "min": [min_pos[0], min_pos[1], min_pos[2]],
            "max": [max_pos[0], max_pos[1], max_pos[2]]
        }));

        // 2. Normals (VEC3 f32) in Y-up
        let norm_offset = bin_buf.len();
        for i in 0..mesh.positions.len() {
            let yn = match mesh.normals.get(i) {
                Some(&n) if n[0].is_finite() && n[1].is_finite() && n[2].is_finite() => {
                    normalize_f32_3(z_up_to_y_up(n))
                }
                _ => [0.0, 1.0, 0.0],
            };
            push_f32_vec3(&mut bin_buf, yn);
        }
        let norm_byte_len = bin_buf.len() - norm_offset;
        let norm_bv_idx = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": norm_offset,
            "byteLength": norm_byte_len,
            "target": TARGET_ARRAY_BUFFER
        }));
        let norm_acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": norm_bv_idx,
            "componentType": COMPONENT_TYPE_FLOAT,
            "count": mesh.positions.len(),
            "type": "VEC3"
        }));

        // 3. Indices (SCALAR u32)
        let idx_offset = bin_buf.len();
        for &idx in &mesh.indices {
            bin_buf.extend_from_slice(&idx.to_le_bytes());
        }
        let idx_byte_len = bin_buf.len() - idx_offset;
        let idx_bv_idx = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": idx_offset,
            "byteLength": idx_byte_len,
            "target": TARGET_ELEMENT_ARRAY_BUFFER
        }));
        let idx_acc_idx = accessors.len();
        accessors.push(json!({
            "bufferView": idx_bv_idx,
            "componentType": COMPONENT_TYPE_UNSIGNED_INT,
            "count": mesh.indices.len(),
            "type": "SCALAR"
        }));

        let mesh_idx = gltf_meshes.len();
        gltf_meshes.push(json!({
            "name": mesh.entity_id,
            "primitives": [{
                "attributes": {
                    "POSITION": pos_acc_idx,
                    "NORMAL": norm_acc_idx
                },
                "indices": idx_acc_idx,
                "material": mat_idx,
                "mode": 4
            }]
        }));

        let node_idx = gltf_nodes.len();
        gltf_nodes.push(json!({
            "name": mesh.entity_id,
            "mesh": mesh_idx,
            "extras": {
                "entityId": mesh.entity_id,
                "entityType": mesh.entity_type,
                "name": mesh.name
            }
        }));
        scene_nodes.push(node_idx);
    }

    while bin_buf.len() % 4 != 0 {
        bin_buf.push(0x00);
    }

    let mut gltf_doc = serde_json::Map::new();
    gltf_doc.insert(
        "asset".to_owned(),
        json!({
            "version": "2.0",
            "generator": "bimbo-render-plan"
        }),
    );
    gltf_doc.insert("scene".to_owned(), json!(0));
    gltf_doc.insert(
        "scenes".to_owned(),
        json!([{
            "name": "BimboModel",
            "nodes": scene_nodes
        }]),
    );
    if !gltf_nodes.is_empty() {
        gltf_doc.insert("nodes".to_owned(), Value::Array(gltf_nodes));
    }
    if !gltf_meshes.is_empty() {
        gltf_doc.insert("meshes".to_owned(), Value::Array(gltf_meshes));
    }
    if !materials.is_empty() {
        gltf_doc.insert("materials".to_owned(), Value::Array(materials));
    }
    if !accessors.is_empty() {
        gltf_doc.insert("accessors".to_owned(), Value::Array(accessors));
    }
    if !buffer_views.is_empty() {
        gltf_doc.insert("bufferViews".to_owned(), Value::Array(buffer_views));
    }
    if !bin_buf.is_empty() {
        gltf_doc.insert(
            "buffers".to_owned(),
            json!([{ "byteLength": bin_buf.len() }]),
        );
    }

    let mut json_bytes = serde_json::to_vec(&Value::Object(gltf_doc)).map_err(|err| {
        RenderError::ExportFailed(format!("glTF JSON serialization failed: {err}"))
    })?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let has_bin = !bin_buf.is_empty();
    let total_len =
        12usize + 8usize + json_bytes.len() + if has_bin { 8usize + bin_buf.len() } else { 0 };
    let total_u32 = u32::try_from(total_len)
        .map_err(|_| RenderError::ExportFailed("glTF binary exceeds 4 GiB limit".to_owned()))?;
    let json_len_u32 = u32::try_from(json_bytes.len())
        .map_err(|_| RenderError::ExportFailed("glTF JSON chunk exceeds 4 GiB".to_owned()))?;

    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(GLTF_MAGIC);
    out.extend_from_slice(&GLTF_VERSION.to_le_bytes());
    out.extend_from_slice(&total_u32.to_le_bytes());

    out.extend_from_slice(&json_len_u32.to_le_bytes());
    out.extend_from_slice(&CHUNK_TYPE_JSON.to_le_bytes());
    out.extend_from_slice(&json_bytes);

    if has_bin {
        let bin_len_u32 = u32::try_from(bin_buf.len())
            .map_err(|_| RenderError::ExportFailed("glTF BIN chunk exceeds 4 GiB".to_owned()))?;
        out.extend_from_slice(&bin_len_u32.to_le_bytes());
        out.extend_from_slice(&CHUNK_TYPE_BIN.to_le_bytes());
        out.extend_from_slice(&bin_buf);
    }

    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use bimbo_schema::{Aabb3, EntityType};

    use super::*;

    #[test]
    fn glb_export_has_valid_header_alignment_materials_and_y_up_conversion() {
        let plan = RenderPlan {
            revision: 3,
            meshes: vec![
                RenderMesh {
                    entity_id: "wall:1".into(),
                    entity_type: EntityType::Wall,
                    name: "South Wall".into(),
                    building_id: Some("bldg:1".into()),
                    storey_id: Some("st:1".into()),
                    material_id: Some("mat:1".into()),
                    color: "#BFBFBF".into(),
                    opacity: 1.0,
                    positions: vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 2.0, 3.0]],
                    normals: vec![[0.0, 0.0, 1.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
                    indices: vec![0, 1, 2],
                    aabb: Aabb3 {
                        min: [0.0, 0.0, 0.0],
                        max: [4.0, 2.0, 3.0],
                    },
                },
                RenderMesh {
                    entity_id: "glass:1".into(),
                    entity_type: EntityType::CurtainWall,
                    name: "Facade".into(),
                    building_id: Some("bldg:1".into()),
                    storey_id: Some("st:1".into()),
                    material_id: Some("mat:glass".into()),
                    color: "#88CCEE".into(),
                    opacity: 0.4,
                    positions: vec![[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 2.0]],
                    normals: vec![[0.0, -1.0, 0.0], [0.0, -1.0, 0.0], [0.0, -1.0, 0.0]],
                    indices: vec![0, 1, 2],
                    aabb: Aabb3 {
                        min: [0.0, 1.0, 0.0],
                        max: [1.0, 1.0, 2.0],
                    },
                },
            ],
            instances: Vec::new(),
            templates: Vec::new(),
            template_instances: Vec::new(),
            lines: Vec::new(),
            world_aabb: None,
        };

        let glb = export_render_plan_to_glb(&plan).unwrap();
        assert!(glb.len() > 20);
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
        let declared_len = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(declared_len, glb.len());
        assert_eq!(glb.len() % 4, 0);

        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        assert_eq!(json_len % 4, 0);
        assert_eq!(
            u32::from_le_bytes(glb[16..20].try_into().unwrap()),
            CHUNK_TYPE_JSON
        );

        let json_slice = &glb[20..20 + json_len];
        let gltf: Value = serde_json::from_slice(json_slice).unwrap();
        assert_eq!(gltf["asset"]["version"], "2.0");
        assert_eq!(gltf["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(gltf["nodes"][0]["name"], "wall:1");
        assert_eq!(gltf["nodes"][0]["extras"]["entityId"], "wall:1");
        assert_eq!(gltf["nodes"][0]["extras"]["entityType"], "Wall");
        assert_eq!(gltf["materials"].as_array().unwrap().len(), 2);
        assert_eq!(gltf["materials"][1]["alphaMode"], "BLEND");

        // Z-up [4.0, 2.0, 3.0] -> Y-up [4.0, 3.0, -2.0]
        let min_bounds = gltf["accessors"][0]["min"].as_array().unwrap();
        let max_bounds = gltf["accessors"][0]["max"].as_array().unwrap();
        assert_eq!(min_bounds[0].as_f64().unwrap(), 0.0);
        assert_eq!(min_bounds[1].as_f64().unwrap(), 0.0);
        assert_eq!(min_bounds[2].as_f64().unwrap(), -2.0);
        assert_eq!(max_bounds[0].as_f64().unwrap(), 4.0);
        assert_eq!(max_bounds[1].as_f64().unwrap(), 3.0);
        assert_eq!(max_bounds[2].as_f64().unwrap(), 0.0);

        let bin_hdr_start = 20 + json_len;
        let bin_len =
            u32::from_le_bytes(glb[bin_hdr_start..bin_hdr_start + 4].try_into().unwrap()) as usize;
        assert_eq!(bin_len % 4, 0);
        assert_eq!(
            u32::from_le_bytes(
                glb[bin_hdr_start + 4..bin_hdr_start + 8]
                    .try_into()
                    .unwrap()
            ),
            CHUNK_TYPE_BIN
        );
        assert_eq!(bin_hdr_start + 8 + bin_len, glb.len());
    }
}
