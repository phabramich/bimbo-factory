use std::collections::BTreeMap;

use bimbo_schema::{Aabb3, EntityId, EntityType};
use serde::{Deserialize, Serialize};

use crate::types::{
    InstanceMeshRef, RenderError, RenderLine, RenderMesh, RenderPlan, RenderTemplate,
    RenderTemplateInstance,
};

pub const BMBP_MAGIC: [u8; 4] = *b"BMBP";
pub const BMBP_VERSION: u32 = 1;
pub const BMBP_VERSION_V2: u32 = 2;
const HEADER_PREFIX_BYTES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum BinaryIndexType {
    #[serde(rename = "u16")]
    U16,
    #[serde(rename = "u32")]
    U32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinaryMeshHeader {
    entity_id: EntityId,
    entity_type: EntityType,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    building_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    material_id: Option<EntityId>,
    color: String,
    opacity: f64,
    #[serde(default = "default_true")]
    double_sided: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aabb: Option<Aabb3>,
    pos_byte_offset: usize,
    pos_float_count: usize,
    norm_byte_offset: usize,
    norm_float_count: usize,
    idx_byte_offset: usize,
    idx_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinaryMeshHeaderV2 {
    entity_id: EntityId,
    entity_type: EntityType,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    building_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storey_id: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    material_id: Option<EntityId>,
    color: String,
    opacity: f64,
    #[serde(default = "default_true")]
    double_sided: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aabb: Option<Aabb3>,
    pos_byte_offset: usize,
    pos_float_count: usize,
    norm_byte_offset: usize,
    norm_float_count: usize,
    idx_byte_offset: usize,
    idx_count: usize,
    idx_type: BinaryIndexType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinaryTemplateHeader {
    id: u32,
    pos_byte_offset: usize,
    pos_float_count: usize,
    norm_byte_offset: usize,
    norm_float_count: usize,
    idx_byte_offset: usize,
    idx_count: usize,
    idx_type: BinaryIndexType,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinaryTemplateInstanceHeader {
    template_id: u32,
    entity_id: EntityId,
    entity_type: EntityType,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    building_idx: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storey_idx: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    material_idx: Option<usize>,
    color_idx: usize,
    opacity: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinaryPlanHeader {
    #[serde(default)]
    doc_id: String,
    revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    affected_entity_ids: Vec<EntityId>,
    bbox: Option<Aabb3>,
    #[serde(default)]
    instances: Vec<InstanceMeshRef>,
    #[serde(default)]
    grid_lines: Vec<RenderLine>,
    #[serde(default)]
    spaces: Vec<serde_json::Value>,
    meshes: Vec<BinaryMeshHeader>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BinaryPlanHeaderV2 {
    #[serde(default)]
    doc_id: String,
    revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    affected_entity_ids: Vec<EntityId>,
    bbox: Option<Aabb3>,
    #[serde(default)]
    instances: Vec<InstanceMeshRef>,
    #[serde(default)]
    grid_lines: Vec<RenderLine>,
    #[serde(default)]
    spaces: Vec<serde_json::Value>,
    #[serde(default)]
    strings: Vec<String>,
    meshes: Vec<BinaryMeshHeaderV2>,
    #[serde(default)]
    templates: Vec<BinaryTemplateHeader>,
    #[serde(default)]
    template_instances: Vec<BinaryTemplateInstanceHeader>,
    #[serde(default)]
    instance_transforms_byte_offset: usize,
    #[serde(default)]
    instance_aabbs_byte_offset: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderPlanBinaryMetadata {
    pub doc_id: String,
    pub base_revision: Option<u64>,
    pub affected_entity_ids: Vec<EntityId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedRenderPlanBinary {
    pub plan: RenderPlan,
    pub metadata: RenderPlanBinaryMetadata,
}

fn default_true() -> bool {
    true
}

/// Encode a [`RenderPlan`] into the compact `BMBP` v1 little-endian binary wire format.
pub fn encode_render_plan_binary(plan: &RenderPlan) -> Result<Vec<u8>, RenderError> {
    encode_render_plan_binary_for_doc("", plan)
}

/// Encode a [`RenderPlan`] with an explicit `docId` in the JSON header.
pub fn encode_render_plan_binary_for_doc(
    doc_id: &str,
    plan: &RenderPlan,
) -> Result<Vec<u8>, RenderError> {
    encode_render_plan_binary_impl(doc_id, plan, None, &[])
}

/// Encode an incremental [`RenderPlan`] diff with revision ownership metadata.
pub fn encode_render_plan_diff_binary_for_doc(
    doc_id: &str,
    base_revision: u64,
    affected_entity_ids: &[EntityId],
    plan: &RenderPlan,
) -> Result<Vec<u8>, RenderError> {
    encode_render_plan_binary_impl(doc_id, plan, Some(base_revision), affected_entity_ids)
}

/// Encode a [`RenderPlan`] into the `BMBP` v2 little-endian binary wire format
/// (with `u16`/`u32` indices, reusable templates, string table, and binary instance buffers).
pub fn encode_render_plan_binary_v2(plan: &RenderPlan) -> Result<Vec<u8>, RenderError> {
    encode_render_plan_binary_v2_for_doc("", plan)
}

/// Encode a [`RenderPlan`] into `BMBP` v2 with an explicit `docId` in the JSON header.
pub fn encode_render_plan_binary_v2_for_doc(
    doc_id: &str,
    plan: &RenderPlan,
) -> Result<Vec<u8>, RenderError> {
    encode_render_plan_binary_v2_impl(doc_id, plan, None, &[])
}

/// Encode an incremental [`RenderPlan`] diff into `BMBP` v2 with revision ownership metadata.
pub fn encode_render_plan_diff_binary_v2_for_doc(
    doc_id: &str,
    base_revision: u64,
    affected_entity_ids: &[EntityId],
    plan: &RenderPlan,
) -> Result<Vec<u8>, RenderError> {
    encode_render_plan_binary_v2_impl(doc_id, plan, Some(base_revision), affected_entity_ids)
}

struct WrittenGeometry {
    pos_byte_offset: usize,
    pos_float_count: usize,
    norm_byte_offset: usize,
    norm_float_count: usize,
    idx_byte_offset: usize,
    idx_count: usize,
    idx_type: BinaryIndexType,
}

fn write_geometry_to_bin(
    bin: &mut Vec<u8>,
    label: &str,
    positions: &[[f64; 3]],
    normals: &[[f64; 3]],
    indices: &[u32],
    allow_u16: bool,
) -> Result<WrittenGeometry, RenderError> {
    if positions.len() != normals.len() {
        return Err(RenderError::ExportFailed(format!(
            "{label} has {} positions but {} normals",
            positions.len(),
            normals.len()
        )));
    }

    let pos_byte_offset = bin.len();
    let pos_float_count = positions.len() * 3;
    for p in positions {
        bin.extend_from_slice(&(p[0] as f32).to_le_bytes());
        bin.extend_from_slice(&(p[1] as f32).to_le_bytes());
        bin.extend_from_slice(&(p[2] as f32).to_le_bytes());
    }

    let norm_byte_offset = bin.len();
    let norm_float_count = normals.len() * 3;
    for n in normals {
        bin.extend_from_slice(&(n[0] as f32).to_le_bytes());
        bin.extend_from_slice(&(n[1] as f32).to_le_bytes());
        bin.extend_from_slice(&(n[2] as f32).to_le_bytes());
    }

    let idx_byte_offset = bin.len();
    let idx_count = indices.len();
    let use_u16 = allow_u16
        && positions.len() <= 65_536
        && indices.iter().all(|&idx| idx <= u32::from(u16::MAX));
    let idx_type = if use_u16 {
        for &idx in indices {
            let v = u16::try_from(idx).map_err(|_| {
                RenderError::ExportFailed(format!("{label} index {idx} overflows u16"))
            })?;
            bin.extend_from_slice(&v.to_le_bytes());
        }
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        BinaryIndexType::U16
    } else {
        for &idx in indices {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        BinaryIndexType::U32
    };

    Ok(WrittenGeometry {
        pos_byte_offset,
        pos_float_count,
        norm_byte_offset,
        norm_float_count,
        idx_byte_offset,
        idx_count,
        idx_type,
    })
}

fn pack_bmbp_payload<H: Serialize>(
    version: u32,
    header: &H,
    bin: &[u8],
) -> Result<Vec<u8>, RenderError> {
    let mut json_bytes = serde_json::to_vec(header)
        .map_err(|e| RenderError::ExportFailed(format!("failed to serialize BMBP header: {e}")))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let json_len_u32 = u32::try_from(json_bytes.len())
        .map_err(|_| RenderError::ExportFailed("BMBP header exceeds 4 GiB".into()))?;

    let mut out = Vec::with_capacity(HEADER_PREFIX_BYTES + json_bytes.len() + bin.len());
    out.extend_from_slice(&BMBP_MAGIC);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&json_len_u32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(bin);
    Ok(out)
}

fn encode_render_plan_binary_impl(
    doc_id: &str,
    plan: &RenderPlan,
    base_revision: Option<u64>,
    affected_entity_ids: &[EntityId],
) -> Result<Vec<u8>, RenderError> {
    let mut bin: Vec<u8> = Vec::new();
    let mut mesh_headers = Vec::with_capacity(plan.meshes.len());

    for mesh in &plan.meshes {
        let label = format!("mesh '{}'", mesh.entity_id);
        let geom = write_geometry_to_bin(
            &mut bin,
            &label,
            &mesh.positions,
            &mesh.normals,
            &mesh.indices,
            false,
        )?;

        mesh_headers.push(BinaryMeshHeader {
            entity_id: mesh.entity_id.clone(),
            entity_type: mesh.entity_type,
            name: mesh.name.clone(),
            building_id: mesh.building_id.clone(),
            storey_id: mesh.storey_id.clone(),
            material_id: mesh.material_id.clone(),
            color: mesh.color.clone(),
            opacity: mesh.opacity,
            double_sided: true,
            aabb: Some(mesh.aabb),
            pos_byte_offset: geom.pos_byte_offset,
            pos_float_count: geom.pos_float_count,
            norm_byte_offset: geom.norm_byte_offset,
            norm_float_count: geom.norm_float_count,
            idx_byte_offset: geom.idx_byte_offset,
            idx_count: geom.idx_count,
        });
    }

    let header = BinaryPlanHeader {
        doc_id: doc_id.to_owned(),
        revision: plan.revision,
        base_revision,
        affected_entity_ids: affected_entity_ids.to_vec(),
        bbox: plan.world_aabb,
        instances: plan.instances.clone(),
        grid_lines: plan.lines.clone(),
        spaces: Vec::new(),
        meshes: mesh_headers,
    };

    pack_bmbp_payload(BMBP_VERSION, &header, &bin)
}

fn intern_string<'a>(
    s: &'a str,
    string_to_idx: &mut BTreeMap<&'a str, usize>,
    strings: &mut Vec<String>,
) -> usize {
    if let Some(&idx) = string_to_idx.get(s) {
        return idx;
    }
    let idx = strings.len();
    strings.push(s.to_owned());
    string_to_idx.insert(s, idx);
    idx
}

fn encode_render_plan_binary_v2_impl(
    doc_id: &str,
    plan: &RenderPlan,
    base_revision: Option<u64>,
    affected_entity_ids: &[EntityId],
) -> Result<Vec<u8>, RenderError> {
    let mut bin: Vec<u8> = Vec::new();
    let mut mesh_headers = Vec::with_capacity(plan.meshes.len());

    for mesh in &plan.meshes {
        let label = format!("mesh '{}'", mesh.entity_id);
        let geom = write_geometry_to_bin(
            &mut bin,
            &label,
            &mesh.positions,
            &mesh.normals,
            &mesh.indices,
            true,
        )?;

        mesh_headers.push(BinaryMeshHeaderV2 {
            entity_id: mesh.entity_id.clone(),
            entity_type: mesh.entity_type,
            name: mesh.name.clone(),
            building_id: mesh.building_id.clone(),
            storey_id: mesh.storey_id.clone(),
            material_id: mesh.material_id.clone(),
            color: mesh.color.clone(),
            opacity: mesh.opacity,
            double_sided: true,
            aabb: Some(mesh.aabb),
            pos_byte_offset: geom.pos_byte_offset,
            pos_float_count: geom.pos_float_count,
            norm_byte_offset: geom.norm_byte_offset,
            norm_float_count: geom.norm_float_count,
            idx_byte_offset: geom.idx_byte_offset,
            idx_count: geom.idx_count,
            idx_type: geom.idx_type,
        });
    }

    let mut template_headers = Vec::with_capacity(plan.templates.len());
    for tmpl in &plan.templates {
        let label = format!("template {}", tmpl.id);
        let geom = write_geometry_to_bin(
            &mut bin,
            &label,
            &tmpl.positions,
            &tmpl.normals,
            &tmpl.indices,
            true,
        )?;
        template_headers.push(BinaryTemplateHeader {
            id: tmpl.id,
            pos_byte_offset: geom.pos_byte_offset,
            pos_float_count: geom.pos_float_count,
            norm_byte_offset: geom.norm_byte_offset,
            norm_float_count: geom.norm_float_count,
            idx_byte_offset: geom.idx_byte_offset,
            idx_count: geom.idx_count,
            idx_type: geom.idx_type,
        });
    }

    let mut string_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    let mut strings: Vec<String> = Vec::new();
    let mut template_instance_headers = Vec::with_capacity(plan.template_instances.len());
    for inst in &plan.template_instances {
        let building_idx = inst
            .building_id
            .as_deref()
            .map(|s| intern_string(s, &mut string_to_idx, &mut strings));
        let storey_idx = inst
            .storey_id
            .as_deref()
            .map(|s| intern_string(s, &mut string_to_idx, &mut strings));
        let material_idx = inst
            .material_id
            .as_deref()
            .map(|s| intern_string(s, &mut string_to_idx, &mut strings));
        let color_idx = intern_string(&inst.color, &mut string_to_idx, &mut strings);
        template_instance_headers.push(BinaryTemplateInstanceHeader {
            template_id: inst.template_id,
            entity_id: inst.entity_id.clone(),
            entity_type: inst.entity_type,
            name: inst.name.clone(),
            building_idx,
            storey_idx,
            material_idx,
            color_idx,
            opacity: inst.opacity,
        });
    }

    let instance_transforms_byte_offset = bin.len();
    for inst in &plan.template_instances {
        for &v in &inst.transform {
            bin.extend_from_slice(&(v as f32).to_le_bytes());
        }
    }

    let instance_aabbs_byte_offset = bin.len();
    for inst in &plan.template_instances {
        for &v in &inst.aabb.min {
            bin.extend_from_slice(&(v as f32).to_le_bytes());
        }
        for &v in &inst.aabb.max {
            bin.extend_from_slice(&(v as f32).to_le_bytes());
        }
    }

    let header = BinaryPlanHeaderV2 {
        doc_id: doc_id.to_owned(),
        revision: plan.revision,
        base_revision,
        affected_entity_ids: affected_entity_ids.to_vec(),
        bbox: plan.world_aabb,
        instances: plan.instances.clone(),
        grid_lines: plan.lines.clone(),
        spaces: Vec::new(),
        strings,
        meshes: mesh_headers,
        templates: template_headers,
        template_instances: template_instance_headers,
        instance_transforms_byte_offset,
        instance_aabbs_byte_offset,
    };

    pack_bmbp_payload(BMBP_VERSION_V2, &header, &bin)
}

/// Decode a `BMBP` v1 or v2 binary payload back into a [`RenderPlan`].
pub fn decode_render_plan_binary(bytes: &[u8]) -> Result<RenderPlan, RenderError> {
    Ok(decode_render_plan_binary_with_metadata(bytes)?.plan)
}

/// Decode a `BMBP` v1 or v2 binary payload together with optional diff metadata.
pub fn decode_render_plan_binary_with_metadata(
    bytes: &[u8],
) -> Result<DecodedRenderPlanBinary, RenderError> {
    if bytes.len() < HEADER_PREFIX_BYTES {
        return Err(RenderError::ExportFailed(
            "BMBP payload shorter than 12-byte header".into(),
        ));
    }
    if bytes[0..4] != BMBP_MAGIC {
        return Err(RenderError::ExportFailed("invalid BMBP magic".into()));
    }
    let version = read_u32_le(bytes, 4)?;
    let json_len = read_u32_le(bytes, 8)? as usize;
    let bin_start = HEADER_PREFIX_BYTES
        .checked_add(json_len)
        .ok_or_else(|| RenderError::ExportFailed("BMBP json_len overflow".into()))?;
    if bin_start > bytes.len() {
        return Err(RenderError::ExportFailed(
            "BMBP json_len exceeds payload size".into(),
        ));
    }
    if json_len % 4 != 0 {
        return Err(RenderError::ExportFailed(
            "BMBP json_len is not 4-byte aligned".into(),
        ));
    }
    let json_slice = &bytes[HEADER_PREFIX_BYTES..bin_start];
    let bin = &bytes[bin_start..];

    match version {
        BMBP_VERSION => decode_v1(json_slice, bin),
        BMBP_VERSION_V2 => decode_v2(json_slice, bin),
        _ => Err(RenderError::ExportFailed(format!(
            "unsupported BMBP version {version}"
        ))),
    }
}

struct DecodedGeometry {
    positions: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    indices: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
fn read_geometry_from_bin(
    bin: &[u8],
    label: &str,
    pos_byte_offset: usize,
    pos_float_count: usize,
    norm_byte_offset: usize,
    norm_float_count: usize,
    idx_byte_offset: usize,
    idx_count: usize,
    idx_type: BinaryIndexType,
) -> Result<DecodedGeometry, RenderError> {
    if pos_float_count % 3 != 0 {
        return Err(RenderError::ExportFailed(format!(
            "{label} posFloatCount {pos_float_count} is not divisible by 3"
        )));
    }
    if norm_float_count % 3 != 0 {
        return Err(RenderError::ExportFailed(format!(
            "{label} normFloatCount {norm_float_count} is not divisible by 3"
        )));
    }

    let pos_slice = slice_bin(bin, pos_byte_offset, pos_float_count, 4)?;
    let norm_slice = slice_bin(bin, norm_byte_offset, norm_float_count, 4)?;
    let positions = decode_vec3_f32(pos_slice)?;
    let normals = decode_vec3_f32(norm_slice)?;
    if positions.len() != normals.len() {
        return Err(RenderError::ExportFailed(format!(
            "{label} has {} positions but {} normals",
            positions.len(),
            normals.len()
        )));
    }
    let indices = match idx_type {
        BinaryIndexType::U16 => decode_u16_slice(slice_bin(bin, idx_byte_offset, idx_count, 2)?)?,
        BinaryIndexType::U32 => decode_u32_slice(slice_bin(bin, idx_byte_offset, idx_count, 4)?)?,
    };
    Ok(DecodedGeometry {
        positions,
        normals,
        indices,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_decoded_mesh(
    bin: &[u8],
    entity_id: EntityId,
    entity_type: EntityType,
    name: String,
    building_id: Option<EntityId>,
    storey_id: Option<EntityId>,
    material_id: Option<EntityId>,
    color: String,
    opacity: f64,
    aabb: Option<Aabb3>,
    pos_byte_offset: usize,
    pos_float_count: usize,
    norm_byte_offset: usize,
    norm_float_count: usize,
    idx_byte_offset: usize,
    idx_count: usize,
    idx_type: BinaryIndexType,
) -> Result<RenderMesh, RenderError> {
    let label = format!("mesh '{entity_id}'");
    let geom = read_geometry_from_bin(
        bin,
        &label,
        pos_byte_offset,
        pos_float_count,
        norm_byte_offset,
        norm_float_count,
        idx_byte_offset,
        idx_count,
        idx_type,
    )?;
    let aabb = aabb.unwrap_or_else(|| {
        Aabb3::from_points(geom.positions.iter().copied()).unwrap_or(Aabb3 {
            min: [0.0, 0.0, 0.0],
            max: [0.0, 0.0, 0.0],
        })
    });
    Ok(RenderMesh {
        entity_id,
        entity_type,
        name,
        building_id,
        storey_id,
        material_id,
        color,
        opacity,
        positions: geom.positions,
        normals: geom.normals,
        indices: geom.indices,
        aabb,
    })
}

fn decode_v1(json_slice: &[u8], bin: &[u8]) -> Result<DecodedRenderPlanBinary, RenderError> {
    let header: BinaryPlanHeader = serde_json::from_slice(json_slice)
        .map_err(|e| RenderError::ExportFailed(format!("invalid BMBP JSON header: {e}")))?;

    let mut meshes = Vec::with_capacity(header.meshes.len());
    for mh in header.meshes {
        meshes.push(build_decoded_mesh(
            bin,
            mh.entity_id,
            mh.entity_type,
            mh.name,
            mh.building_id,
            mh.storey_id,
            mh.material_id,
            mh.color,
            mh.opacity,
            mh.aabb,
            mh.pos_byte_offset,
            mh.pos_float_count,
            mh.norm_byte_offset,
            mh.norm_float_count,
            mh.idx_byte_offset,
            mh.idx_count,
            BinaryIndexType::U32,
        )?);
    }

    let metadata = RenderPlanBinaryMetadata {
        doc_id: header.doc_id,
        base_revision: header.base_revision,
        affected_entity_ids: header.affected_entity_ids,
    };
    let plan = RenderPlan {
        revision: header.revision,
        meshes,
        instances: header.instances,
        templates: Vec::new(),
        template_instances: Vec::new(),
        lines: header.grid_lines,
        world_aabb: header.bbox,
    };
    Ok(DecodedRenderPlanBinary { plan, metadata })
}

fn decode_v2(json_slice: &[u8], bin: &[u8]) -> Result<DecodedRenderPlanBinary, RenderError> {
    let header: BinaryPlanHeaderV2 = serde_json::from_slice(json_slice)
        .map_err(|e| RenderError::ExportFailed(format!("invalid BMBP v2 JSON header: {e}")))?;

    let mut meshes = Vec::with_capacity(header.meshes.len());
    for mh in header.meshes {
        meshes.push(build_decoded_mesh(
            bin,
            mh.entity_id,
            mh.entity_type,
            mh.name,
            mh.building_id,
            mh.storey_id,
            mh.material_id,
            mh.color,
            mh.opacity,
            mh.aabb,
            mh.pos_byte_offset,
            mh.pos_float_count,
            mh.norm_byte_offset,
            mh.norm_float_count,
            mh.idx_byte_offset,
            mh.idx_count,
            mh.idx_type,
        )?);
    }

    let mut templates = Vec::with_capacity(header.templates.len());
    for th in header.templates {
        let label = format!("template {}", th.id);
        let geom = read_geometry_from_bin(
            bin,
            &label,
            th.pos_byte_offset,
            th.pos_float_count,
            th.norm_byte_offset,
            th.norm_float_count,
            th.idx_byte_offset,
            th.idx_count,
            th.idx_type,
        )?;
        templates.push(RenderTemplate {
            id: th.id,
            positions: geom.positions,
            normals: geom.normals,
            indices: geom.indices,
        });
    }

    let inst_count = header.template_instances.len();
    let transform_floats = inst_count.checked_mul(16).ok_or_else(|| {
        RenderError::ExportFailed("templateInstances transform count overflow".into())
    })?;
    let aabb_floats = inst_count
        .checked_mul(6)
        .ok_or_else(|| RenderError::ExportFailed("templateInstances aabb count overflow".into()))?;
    let transforms_slice = slice_bin(
        bin,
        header.instance_transforms_byte_offset,
        transform_floats,
        4,
    )?;
    let aabbs_slice = slice_bin(bin, header.instance_aabbs_byte_offset, aabb_floats, 4)?;

    let resolve_string = |idx: usize, field: &str| -> Result<String, RenderError> {
        header.strings.get(idx).cloned().ok_or_else(|| {
            RenderError::ExportFailed(format!("BMBP v2 {field} string index {idx} out of bounds"))
        })
    };

    let mut template_instances = Vec::with_capacity(inst_count);
    for (i, tih) in header.template_instances.into_iter().enumerate() {
        let building_id = tih
            .building_idx
            .map(|idx| resolve_string(idx, "buildingIdx"))
            .transpose()?;
        let storey_id = tih
            .storey_idx
            .map(|idx| resolve_string(idx, "storeyIdx"))
            .transpose()?;
        let material_id = tih
            .material_idx
            .map(|idx| resolve_string(idx, "materialIdx"))
            .transpose()?;
        let color = resolve_string(tih.color_idx, "colorIdx")?;

        let transform = decode_mat4_f32(&transforms_slice[i * 64..(i + 1) * 64])?;
        let aabb = decode_aabb_f32(&aabbs_slice[i * 24..(i + 1) * 24])?;

        template_instances.push(RenderTemplateInstance {
            entity_id: tih.entity_id,
            entity_type: tih.entity_type,
            name: tih.name,
            building_id,
            storey_id,
            material_id,
            color,
            opacity: tih.opacity,
            template_id: tih.template_id,
            transform,
            aabb,
        });
    }

    let metadata = RenderPlanBinaryMetadata {
        doc_id: header.doc_id,
        base_revision: header.base_revision,
        affected_entity_ids: header.affected_entity_ids,
    };
    let plan = RenderPlan {
        revision: header.revision,
        meshes,
        instances: header.instances,
        templates,
        template_instances,
        lines: header.grid_lines,
        world_aabb: header.bbox,
    };
    Ok(DecodedRenderPlanBinary { plan, metadata })
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, RenderError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| RenderError::ExportFailed("unexpected EOF reading u32".into()))?;
    let arr: [u8; 4] = slice
        .try_into()
        .map_err(|_| RenderError::ExportFailed("failed to read 4-byte u32".into()))?;
    Ok(u32::from_le_bytes(arr))
}

fn read_f32_le(bytes: &[u8]) -> Result<f64, RenderError> {
    let arr: [u8; 4] = bytes
        .try_into()
        .map_err(|_| RenderError::ExportFailed("failed to read 4-byte f32".into()))?;
    Ok(f64::from(f32::from_le_bytes(arr)))
}

fn slice_bin(
    bin: &[u8],
    byte_offset: usize,
    elem_count: usize,
    elem_size: usize,
) -> Result<&[u8], RenderError> {
    if byte_offset % 4 != 0 {
        return Err(RenderError::ExportFailed(format!(
            "BIN offset {byte_offset} is not 4-byte aligned"
        )));
    }
    let byte_len = elem_count
        .checked_mul(elem_size)
        .ok_or_else(|| RenderError::ExportFailed("BIN byte length overflow".into()))?;
    let end = byte_offset
        .checked_add(byte_len)
        .ok_or_else(|| RenderError::ExportFailed("BIN slice end overflow".into()))?;
    bin.get(byte_offset..end)
        .ok_or_else(|| RenderError::ExportFailed("BIN slice out of bounds".into()))
}

fn decode_vec3_f32(slice: &[u8]) -> Result<Vec<[f64; 3]>, RenderError> {
    let mut out = Vec::with_capacity(slice.len() / 12);
    for chunk in slice.chunks_exact(12) {
        out.push([
            read_f32_le(&chunk[0..4])?,
            read_f32_le(&chunk[4..8])?,
            read_f32_le(&chunk[8..12])?,
        ]);
    }
    Ok(out)
}

fn decode_mat4_f32(slice: &[u8]) -> Result<[f64; 16], RenderError> {
    let mut out = [0.0; 16];
    for (slot, chunk) in out.iter_mut().zip(slice.chunks_exact(4)) {
        *slot = read_f32_le(chunk)?;
    }
    Ok(out)
}

fn decode_aabb_f32(slice: &[u8]) -> Result<Aabb3, RenderError> {
    Ok(Aabb3 {
        min: [
            read_f32_le(&slice[0..4])?,
            read_f32_le(&slice[4..8])?,
            read_f32_le(&slice[8..12])?,
        ],
        max: [
            read_f32_le(&slice[12..16])?,
            read_f32_le(&slice[16..20])?,
            read_f32_le(&slice[20..24])?,
        ],
    })
}

fn decode_u16_slice(slice: &[u8]) -> Result<Vec<u32>, RenderError> {
    let mut out = Vec::with_capacity(slice.len() / 2);
    for chunk in slice.chunks_exact(2) {
        let v: [u8; 2] = chunk
            .try_into()
            .map_err(|_| RenderError::ExportFailed("invalid u16 index".into()))?;
        out.push(u32::from(u16::from_le_bytes(v)));
    }
    Ok(out)
}

fn decode_u32_slice(slice: &[u8]) -> Result<Vec<u32>, RenderError> {
    let mut out = Vec::with_capacity(slice.len() / 4);
    for chunk in slice.chunks_exact(4) {
        let v: [u8; 4] = chunk
            .try_into()
            .map_err(|_| RenderError::ExportFailed("invalid u32 index".into()))?;
        out.push(u32::from_le_bytes(v));
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sample_plan() -> RenderPlan {
        RenderPlan {
            revision: 42,
            meshes: vec![RenderMesh {
                entity_id: "wall:1".into(),
                entity_type: EntityType::Wall,
                name: "South Wall".into(),
                building_id: Some("bldg:1".into()),
                storey_id: Some("storey:1".into()),
                material_id: Some("mat:1".into()),
                color: "#d4d4d8".into(),
                opacity: 0.95,
                positions: vec![
                    [0.0, 0.0, 0.0],
                    [5.125, 0.0, 0.0],
                    [5.125, 0.2, 3.0],
                    [0.0, 0.2, 3.0],
                ],
                normals: vec![
                    [0.0, -1.0, 0.0],
                    [0.0, -1.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                ],
                indices: vec![0, 1, 2, 0, 2, 3],
                aabb: Aabb3 {
                    min: [0.0, 0.0, 0.0],
                    max: [5.125, 0.2, 3.0],
                },
            }],
            instances: vec![InstanceMeshRef {
                entity_id: "inst:1".into(),
                sha256: "a".repeat(64),
                format: "glb".into(),
                transform: [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 2.0, 0.0, 1.0,
                ],
                mirrored: false,
                material_override_color: None,
                bbox: Aabb3 {
                    min: [0.5, 1.5, 0.0],
                    max: [1.5, 2.5, 1.0],
                },
            }],
            templates: Vec::new(),
            template_instances: Vec::new(),
            lines: vec![RenderLine {
                entity_id: "grid:a".into(),
                entity_type: EntityType::GridAxis,
                label: "A".into(),
                building_id: Some("bldg:1".into()),
                start: [0.0, 0.0, 0.0],
                end: [0.0, 10.0, 0.0],
                color: "#64748b".into(),
            }],
            world_aabb: Some(Aabb3 {
                min: [0.0, 0.0, 0.0],
                max: [5.125, 10.0, 3.0],
            }),
        }
    }

    #[test]
    fn bmbp_binary_roundtrip_matches_within_f32_precision() {
        let plan = sample_plan();

        let bytes = encode_render_plan_binary_for_doc("doc:test", &plan).unwrap();
        assert_eq!(&bytes[0..4], b"BMBP");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 1);
        let json_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        assert_eq!(json_len % 4, 0);

        let decoded = decode_render_plan_binary(&bytes).unwrap();
        assert_eq!(decoded.revision, plan.revision);
        assert_eq!(decoded.instances, plan.instances);
        assert_eq!(decoded.lines, plan.lines);
        assert_eq!(decoded.world_aabb, plan.world_aabb);
        assert!(decoded.templates.is_empty());
        assert!(decoded.template_instances.is_empty());
        assert_eq!(decoded.meshes.len(), 1);

        let m_in = &plan.meshes[0];
        let m_out = &decoded.meshes[0];
        assert_eq!(m_out.entity_id, m_in.entity_id);
        assert_eq!(m_out.entity_type, m_in.entity_type);
        assert_eq!(m_out.name, m_in.name);
        assert_eq!(m_out.building_id, m_in.building_id);
        assert_eq!(m_out.storey_id, m_in.storey_id);
        assert_eq!(m_out.material_id, m_in.material_id);
        assert_eq!(m_out.color, m_in.color);
        assert!((m_out.opacity - m_in.opacity).abs() < 1e-9);
        assert_eq!(m_out.indices, m_in.indices);
        assert_eq!(m_out.positions.len(), m_in.positions.len());
        assert_eq!(m_out.normals.len(), m_in.normals.len());

        for (a, b) in m_in.positions.iter().zip(m_out.positions.iter()) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-5);
            }
        }
        for (a, b) in m_in.normals.iter().zip(m_out.normals.iter()) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-5);
            }
        }

        let decoded_meta = decode_render_plan_binary_with_metadata(&bytes).unwrap();
        assert_eq!(decoded_meta.metadata.doc_id, "doc:test");
        assert_eq!(decoded_meta.metadata.base_revision, None);
        assert!(decoded_meta.metadata.affected_entity_ids.is_empty());

        let affected = vec!["wall:1".to_owned(), "open:1".to_owned()];
        let diff_bytes =
            encode_render_plan_diff_binary_for_doc("doc:test", 41, &affected, &plan).unwrap();
        let decoded_diff = decode_render_plan_binary_with_metadata(&diff_bytes).unwrap();
        assert_eq!(decoded_diff.plan.revision, plan.revision);
        assert_eq!(decoded_diff.metadata.base_revision, Some(41));
        assert_eq!(decoded_diff.metadata.affected_entity_ids, affected);
        assert_eq!(decoded_diff.plan.meshes.len(), 1);
    }

    #[test]
    fn bmbp_v2_roundtrip_with_u16_odd_indices_templates_string_table_and_diff() {
        let mut plan = sample_plan();
        // Odd number of indices (3) forces 2-byte padding after u16 index slice.
        plan.meshes.push(RenderMesh {
            entity_id: "tri:odd".into(),
            entity_type: EntityType::Mass,
            name: "Odd Tri".into(),
            building_id: None,
            storey_id: None,
            material_id: None,
            color: "#ff0000".into(),
            opacity: 1.0,
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
            aabb: Aabb3 {
                min: [0.0, 0.0, 0.0],
                max: [1.0, 1.0, 0.0],
            },
        });
        plan.templates = vec![
            RenderTemplate {
                id: 0,
                positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                indices: vec![0, 1, 2],
            },
            RenderTemplate {
                id: 1,
                positions: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                ],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                indices: vec![0, 1, 2, 0, 2, 3],
            },
        ];
        plan.template_instances = vec![
            RenderTemplateInstance {
                entity_id: "mnode:1".into(),
                entity_type: EntityType::MepNode,
                name: "Node 1".into(),
                building_id: Some("bldg:1".into()),
                storey_id: Some("storey:1".into()),
                material_id: None,
                color: "#1E88E5".into(),
                opacity: 1.0,
                template_id: 0,
                transform: [
                    0.05, 0.0, 0.0, 0.0, 0.0, 0.05, 0.0, 0.0, 0.0, 0.0, 0.05, 0.0, 1.0, 2.0, 3.0,
                    1.0,
                ],
                aabb: Aabb3 {
                    min: [0.95, 1.95, 2.95],
                    max: [1.05, 2.05, 3.05],
                },
            },
            RenderTemplateInstance {
                entity_id: "mseg:1".into(),
                entity_type: EntityType::MepSegment,
                name: "Seg 1 (Insulation)".into(),
                building_id: Some("bldg:1".into()),
                storey_id: Some("storey:1".into()),
                material_id: Some("mat:ins".into()),
                color: "#1E88E5".into(),
                opacity: 0.35,
                template_id: 1,
                transform: [
                    0.08, 0.0, 0.0, 0.0, 0.0, 0.08, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 1.0, 2.0, 3.0,
                    1.0,
                ],
                aabb: Aabb3 {
                    min: [0.92, 1.92, 3.0],
                    max: [1.08, 2.08, 7.0],
                },
            },
        ];

        let bytes = encode_render_plan_binary_v2_for_doc("doc:v2", &plan).unwrap();
        assert_eq!(&bytes[0..4], b"BMBP");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
        let json_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        assert_eq!(json_len % 4, 0);
        assert_eq!(bytes.len() % 4, 0);

        let header_json: serde_json::Value =
            serde_json::from_slice(&bytes[12..12 + json_len]).unwrap();
        assert_eq!(header_json["meshes"][0]["idxType"], "u16");
        assert_eq!(header_json["meshes"][1]["idxType"], "u16");
        assert_eq!(header_json["templates"][0]["idxType"], "u16");
        assert_eq!(header_json["templates"][1]["idxType"], "u16");
        assert_eq!(header_json["strings"].as_array().unwrap().len(), 4);
        assert_eq!(
            header_json["instanceTransformsByteOffset"]
                .as_u64()
                .unwrap()
                % 4,
            0
        );
        assert_eq!(
            header_json["instanceAabbsByteOffset"].as_u64().unwrap() % 4,
            0
        );

        let decoded = decode_render_plan_binary_with_metadata(&bytes).unwrap();
        assert_eq!(decoded.metadata.doc_id, "doc:v2");
        assert_eq!(decoded.metadata.base_revision, None);
        assert_eq!(decoded.plan.meshes.len(), 2);
        assert_eq!(decoded.plan.templates.len(), 2);
        assert_eq!(decoded.plan.template_instances.len(), 2);

        for (t_in, t_out) in plan.templates.iter().zip(decoded.plan.templates.iter()) {
            assert_eq!(t_out.id, t_in.id);
            assert_eq!(t_out.indices, t_in.indices);
            assert_eq!(t_out.positions.len(), t_in.positions.len());
            assert_eq!(t_out.normals.len(), t_in.normals.len());
        }
        for (i_in, i_out) in plan
            .template_instances
            .iter()
            .zip(decoded.plan.template_instances.iter())
        {
            assert_eq!(i_out.entity_id, i_in.entity_id);
            assert_eq!(i_out.entity_type, i_in.entity_type);
            assert_eq!(i_out.name, i_in.name);
            assert_eq!(i_out.building_id, i_in.building_id);
            assert_eq!(i_out.storey_id, i_in.storey_id);
            assert_eq!(i_out.material_id, i_in.material_id);
            assert_eq!(i_out.color, i_in.color);
            assert!((i_out.opacity - i_in.opacity).abs() < 1e-9);
            assert_eq!(i_out.template_id, i_in.template_id);
            for k in 0..16 {
                assert!((i_out.transform[k] - i_in.transform[k]).abs() < 1e-5);
            }
            for k in 0..3 {
                assert!((i_out.aabb.min[k] - i_in.aabb.min[k]).abs() < 1e-5);
                assert!((i_out.aabb.max[k] - i_in.aabb.max[k]).abs() < 1e-5);
            }
        }

        let affected = vec!["mnode:1".to_owned(), "mseg:1".to_owned()];
        let diff_bytes =
            encode_render_plan_diff_binary_v2_for_doc("doc:v2", 40, &affected, &plan).unwrap();
        let diff_decoded = decode_render_plan_binary_with_metadata(&diff_bytes).unwrap();
        assert_eq!(diff_decoded.metadata.doc_id, "doc:v2");
        assert_eq!(diff_decoded.metadata.base_revision, Some(40));
        assert_eq!(diff_decoded.metadata.affected_entity_ids, affected);
        assert_eq!(diff_decoded.plan.template_instances.len(), 2);
    }

    #[test]
    fn bmbp_v2_uses_u32_indices_when_mesh_exceeds_u16_limit() {
        let count = 65_537usize;
        let positions = vec![[0.0, 0.0, 0.0]; count];
        let normals = vec![[0.0, 0.0, 1.0]; count];
        let indices = vec![0, 1, 65_536];
        let plan = RenderPlan {
            revision: 1,
            meshes: vec![RenderMesh {
                entity_id: "big:1".into(),
                entity_type: EntityType::Terrain,
                name: "Big".into(),
                building_id: None,
                storey_id: None,
                material_id: None,
                color: "#7CB342".into(),
                opacity: 1.0,
                positions,
                normals,
                indices: indices.clone(),
                aabb: Aabb3 {
                    min: [0.0, 0.0, 0.0],
                    max: [0.0, 0.0, 0.0],
                },
            }],
            instances: Vec::new(),
            templates: Vec::new(),
            template_instances: Vec::new(),
            lines: Vec::new(),
            world_aabb: None,
        };

        let bytes = encode_render_plan_binary_v2(&plan).unwrap();
        let json_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let header_json: serde_json::Value =
            serde_json::from_slice(&bytes[12..12 + json_len]).unwrap();
        assert_eq!(header_json["meshes"][0]["idxType"], "u32");

        let decoded = decode_render_plan_binary(&bytes).unwrap();
        assert_eq!(decoded.meshes[0].indices, indices);
    }
}
