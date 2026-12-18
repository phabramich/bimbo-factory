//! One row per space. A room may belong to several zones at once.
use std::collections::BTreeMap;

use bimbo_engine::{coordination_report, RoomScheduleRow};
use bimbo_render_plan::ifc::entity_ifc_guid;
use bimbo_schema::{BimboModel, Entity, ModelIndex};
use factory_vcs::VcsError;
use serde::Serialize;

use crate::FactoryApiError;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRow {
    #[serde(flatten)]
    room: RoomScheduleRow,
    ifc_global_id: String,
    building: String,
    section: String,
    storey: String,
    base_offset: f64,
    created_phase: String,
    demolished_phase: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomChange {
    id: String,
    before: Option<RoomRow>,
    after: Option<RoomRow>,
    outline_changed: bool,
}

fn rows(model: &BimboModel) -> Result<BTreeMap<String, RoomRow>, FactoryApiError> {
    let index = ModelIndex::build(model);
    let name = |id: Option<&str>| {
        id.and_then(|id| index.get(id))
            .map(|e| e.name().to_owned())
            .unwrap_or_default()
    };
    let mut result = BTreeMap::new();
    for room in coordination_report(model, None)?.rooms {
        let entity = &model.entities[&room.id];
        let Entity::Space(space) = entity.as_ref() else {
            continue;
        };
        let phase = space.meta.phase.as_ref();
        result.insert(
            room.id.clone(),
            RoomRow {
                ifc_global_id: entity_ifc_guid(entity),
                building: name(index.building_of(&room.id)),
                section: name(index.section_of(&room.id)),
                storey: name(Some(&room.storey_id)),
                base_offset: space.base_offset,
                created_phase: name(phase.map(|p| p.created_phase_id.as_str())),
                demolished_phase: name(phase.and_then(|p| p.demolished_phase_id.as_deref())),
                room,
            },
        );
    }
    Ok(result)
}

pub fn compare_rooms(
    base: &BimboModel,
    candidate: &BimboModel,
) -> Result<Vec<RoomChange>, FactoryApiError> {
    let mut old = rows(base)?;
    let mut changes = Vec::new();
    for (id, after) in rows(candidate)? {
        let before = old.remove(&id);
        let outline_changed = matches!(
            (base.entities.get(&id).map(AsRef::as_ref), candidate.entities[&id].as_ref()),
            (Some(Entity::Space(a)), Entity::Space(b)) if a.geometry != b.geometry
        );
        if outline_changed || before.as_ref() != Some(&after) {
            changes.push(RoomChange {
                id,
                before,
                after: Some(after),
                outline_changed,
            });
        }
    }
    changes.extend(old.into_iter().map(|(id, before)| RoomChange {
        id,
        before: Some(before),
        after: None,
        outline_changed: false,
    }));
    Ok(changes)
}

// Quote text cells and neutralize spreadsheet formulas, including after leading whitespace.
fn cell(text: &str) -> String {
    let prefix = if text.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", text.replace('"', "\"\""))
}

fn decimal(value: f64) -> String {
    format!("{value:.6}").replace('.', ",")
}

pub fn rooms_csv(model: &BimboModel) -> Result<Vec<u8>, FactoryApiError> {
    let mut out = String::from("\u{feff}Здание;Секция;Этаж;Номер;Помещение;Назначение;Зоны;Площадь м²;Высота м;Объём м³;Смещение м;Без отопления;Создано;Демонтировано;EntityId;IfcGlobalId\r\n");
    let mut list: Vec<_> = rows(model)?.into_values().collect();
    list.sort_by(|a, b| {
        (
            &a.building,
            &a.section,
            &a.storey,
            &a.room.number,
            &a.room.id,
        )
            .cmp(&(
                &b.building,
                &b.section,
                &b.storey,
                &b.room.number,
                &b.room.id,
            ))
    });
    for row in list {
        let r = row.room;
        let zones = r
            .zones
            .iter()
            .map(|z| match &z.unit_code {
                Some(code) => format!("{code} {}", z.name),
                None => z.name.clone(),
            })
            .collect::<Vec<_>>()
            .join(" | ");
        let function =
            serde_json::to_value(r.function).map_err(|e| VcsError::Serialization(e.to_string()))?;
        out.push_str(
            &[
                cell(&row.building),
                cell(&row.section),
                cell(&row.storey),
                cell(r.number.as_deref().unwrap_or_default()),
                cell(&r.name),
                cell(function.as_str().unwrap_or_default()),
                cell(&zones),
                decimal(r.area_m2),
                decimal(r.height),
                decimal(r.area_m2 * r.height),
                decimal(row.base_offset),
                cell(if r.unheated { "да" } else { "нет" }),
                cell(&row.created_phase),
                cell(&row.demolished_phase),
                cell(&r.id),
                cell(&row.ifc_global_id),
            ]
            .join(";"),
        );
        out.push_str("\r\n");
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_escapes_spreadsheet_formulas_and_quotes() {
        assert_eq!(cell("  =1+1"), "\"'  =1+1\"");
        assert_eq!(cell("А; \"Б\""), "\"А; \"\"Б\"\"\"");
        assert_eq!(decimal(-0.2), "-0,200000");
    }
}
