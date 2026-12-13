use bimbo_schema::{Aabb3, EntityId, EntityType};
use serde::{Deserialize, Serialize};

use crate::types::{InstanceMeshRef, RenderError, RenderLine, RenderMesh, RenderPlan};

pub const BMBP_MAGIC: [u8; 4] = *b"BMBP";
pub const BMBP_VERSION: u32 = 1;
const HEADER_PREFIX_BYTES: usize = 12;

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

fn encode_render_plan_binary_impl(
    doc_id: &str,
    plan: &RenderPlan,
    base_revision: Option<u64>,
    affected_entity_ids: &[EntityId],
) -> Result<Vec<u8>, RenderError> {
    let mut bin: Vec<u8> = Vec::new();
    let mut mesh_headers = Vec::with_capacity(plan.meshes.len());

    for mesh in &plan.meshes {
        if mesh.positions.len() != mesh.normals.len() {
            return Err(RenderError::ExportFailed(format!(
                "mesh '{}' has {} positions but {} normals",
                mesh.entity_id,
                mesh.positions.len(),
                mesh.normals.len()
            )));
        }

        let pos_byte_offset = bin.len();
        let pos_float_count = mesh.positions.len() * 3;
        for p in &mesh.positions {
            bin.extend_from_slice(&(p[0] as f32).to_le_bytes());
            bin.extend_from_slice(&(p[1] as f32).to_le_bytes());
            bin.extend_from_slice(&(p[2] as f32).to_le_bytes());
        }

        let norm_byte_offset = bin.len();
        let norm_float_count = mesh.normals.len() * 3;
        for n in &mesh.normals {
            bin.extend_from_slice(&(n[0] as f32).to_le_bytes());
            bin.extend_from_slice(&(n[1] as f32).to_le_bytes());
            bin.extend_from_slice(&(n[2] as f32).to_le_bytes());
        }

        let idx_byte_offset = bin.len();
        let idx_count = mesh.indices.len();
        for &idx in &mesh.indices {
            bin.extend_from_slice(&idx.to_le_bytes());
        }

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
            pos_byte_offset,
            pos_float_count,
            norm_byte_offset,
            norm_float_count,
            idx_byte_offset,
            idx_count,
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

    let mut json_bytes = serde_json::to_vec(&header)
        .map_err(|e| RenderError::ExportFailed(format!("failed to serialize BMBP header: {e}")))?;
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let json_len_u32 = u32::try_from(json_bytes.len())
        .map_err(|_| RenderError::ExportFailed("BMBP header exceeds 4 GiB".into()))?;

    let mut out = Vec::with_capacity(HEADER_PREFIX_BYTES + json_bytes.len() + bin.len());
    out.extend_from_slice(&BMBP_MAGIC);
    out.extend_from_slice(&BMBP_VERSION.to_le_bytes());
    out.extend_from_slice(&json_len_u32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&bin);
    Ok(out)
}

/// Decode a `BMBP` v1 binary payload back into a [`RenderPlan`].
pub fn decode_render_plan_binary(bytes: &[u8]) -> Result<RenderPlan, RenderError> {
    Ok(decode_render_plan_binary_with_metadata(bytes)?.plan)
}

/// Decode a `BMBP` v1 binary payload together with optional diff metadata.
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
    if version != BMBP_VERSION {
        return Err(RenderError::ExportFailed(format!(
            "unsupported BMBP version {version}"
        )));
    }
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

    let header: BinaryPlanHeader =
        serde_json::from_slice(&bytes[HEADER_PREFIX_BYTES..bin_start])
            .map_err(|e| RenderError::ExportFailed(format!("invalid BMBP JSON header: {e}")))?;
    let bin = &bytes[bin_start..];

    let mut meshes = Vec::with_capacity(header.meshes.len());
    for mh in header.meshes {
        if mh.pos_float_count % 3 != 0 {
            return Err(RenderError::ExportFailed(format!(
                "mesh '{}' posFloatCount {} is not divisible by 3",
                mh.entity_id, mh.pos_float_count
            )));
        }
        if mh.norm_float_count % 3 != 0 {
            return Err(RenderError::ExportFailed(format!(
                "mesh '{}' normFloatCount {} is not divisible by 3",
                mh.entity_id, mh.norm_float_count
            )));
        }

        let pos_slice = slice_bin(bin, mh.pos_byte_offset, mh.pos_float_count, 4)?;
        let norm_slice = slice_bin(bin, mh.norm_byte_offset, mh.norm_float_count, 4)?;
        let idx_slice = slice_bin(bin, mh.idx_byte_offset, mh.idx_count, 4)?;

        let positions = decode_vec3_f32(pos_slice)?;
        let normals = decode_vec3_f32(norm_slice)?;
        let indices = decode_u32_slice(idx_slice)?;

        let aabb = mh.aabb.unwrap_or_else(|| {
            Aabb3::from_points(positions.iter().copied()).unwrap_or(Aabb3 {
                min: [0.0, 0.0, 0.0],
                max: [0.0, 0.0, 0.0],
            })
        });

        meshes.push(RenderMesh {
            entity_id: mh.entity_id,
            entity_type: mh.entity_type,
            name: mh.name,
            building_id: mh.building_id,
            storey_id: mh.storey_id,
            material_id: mh.material_id,
            color: mh.color,
            opacity: mh.opacity,
            positions,
            normals,
            indices,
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
        let x: [u8; 4] = chunk[0..4]
            .try_into()
            .map_err(|_| RenderError::ExportFailed("invalid f32 x".into()))?;
        let y: [u8; 4] = chunk[4..8]
            .try_into()
            .map_err(|_| RenderError::ExportFailed("invalid f32 y".into()))?;
        let z: [u8; 4] = chunk[8..12]
            .try_into()
            .map_err(|_| RenderError::ExportFailed("invalid f32 z".into()))?;
        out.push([
            f64::from(f32::from_le_bytes(x)),
            f64::from(f32::from_le_bytes(y)),
            f64::from(f32::from_le_bytes(z)),
        ]);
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

    #[test]
    fn bmbp_binary_roundtrip_matches_within_f32_precision() {
        let plan = RenderPlan {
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
        };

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
}
