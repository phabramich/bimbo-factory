use std::collections::BTreeMap;
use std::process::Command;

use bimbo_engine::{BimEngine, CoordinationReport};
use bimbo_render_plan::{build_render_plan, render_storey_svg, RenderPlanOptions, SvgOptions};

#[test]
fn studio_schedules_match_reopened_geometry() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("studio.db");
    let run = |args: &[&str]| -> std::io::Result<Vec<u8>> {
        let output = Command::new(env!("CARGO_BIN_EXE_bimbo"))
            .arg("--db")
            .arg(&db)
            .args(args)
            .output()?;
        assert!(
            output.status.success(),
            "{args:?}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output.stdout)
    };
    run(&["init", "--id", "studio", "--name", "Northlight Studio"])?;
    run(&[
        "commit",
        "studio",
        "--base-rev",
        "0",
        "--file",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/coordination.intent.json"
        ),
    ])?;

    let report: CoordinationReport = serde_json::from_slice(&run(&["coordination", "studio"])?)?;
    let engine = BimEngine::open_sqlite(db)?;
    let model = engine.get_snapshot("studio")?;
    assert_eq!(report.revision, 1);
    assert_eq!(report.revision, model.revision);
    let diagnostics = bimbo_intents::check_model(&model);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");
    let clashes = engine.detect_clashes("studio", 0.0)?;
    assert!(clashes.is_empty(), "{clashes:#?}");

    let plan = build_render_plan(
        &model,
        &RenderPlanOptions {
            storey_ids: Some(vec!["storey:ground".into()]),
            include_spaces: true,
            ..Default::default()
        },
    );
    let colors: BTreeMap<_, _> = plan
        .meshes
        .iter()
        .map(|mesh| (mesh.entity_id.as_str(), mesh.color.as_str()))
        .collect();
    let svg = render_storey_svg(&model, "storey:ground", &SvgOptions::default())?;

    assert_eq!(report.rooms.len(), 5);
    let area: f64 = report.rooms.iter().map(|room| room.area_m2).sum();
    assert!((area - 102.759).abs() < 1e-6);
    for room in &report.rooms {
        assert!(room.number.is_some() && !room.zones.is_empty());
        assert!(colors.contains_key(room.id.as_str()));
        assert!(svg.contains(&format!(r#"data-entity-id="{}""#, room.id)));
    }
    assert_eq!(report.systems.len(), 8);
    for system in &report.systems {
        assert_eq!(system.component_count, 1);
        assert!(system.open_end_ids.is_empty());
        assert_eq!(system.equipment_ids.len(), 2);
        assert!(!system.segment_ids.is_empty());
        assert!(system.length_m > 0.0);
        assert!(svg.contains(&format!(r#"data-system-id="{}""#, system.id)));
        for id in &system.equipment_ids {
            assert!(colors.contains_key(id.as_str()));
        }
        for id in &system.segment_ids {
            assert_eq!(
                colors.get(id.as_str()).copied(),
                Some(system.color.as_str())
            );
            assert!(svg.contains(&format!(r#"data-entity-id="{id}""#)));
        }
    }
    Ok(())
}
