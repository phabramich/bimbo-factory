#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bimbo_engine::BimEngine;
use bimbo_render_plan::RenderPlan;
use bimbo_schema::EntityType;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::{self, Message as WsMsg};

fn bimbo_bin() -> &'static str {
    env!("CARGO_BIN_EXE_bimbo")
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/two-storey-house.intent.json")
}

fn legacy_v01_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/legacy-v01.bimbo.json")
}

fn multi_section_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/multi-section-building.intent.json")
}

fn run_bimbo(args: &[&str]) -> Output {
    Command::new(bimbo_bin())
        .args(args)
        .output()
        .expect("failed to execute bimbo binary")
}

fn run_bimbo_json(args: &[&str]) -> (i32, Value, String) {
    let out = run_bimbo(args);
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8(out.stdout).expect("stdout must be UTF-8");
    let stderr = String::from_utf8(out.stderr).expect("stderr must be UTF-8");
    let val: Value = serde_json::from_str(&stdout).unwrap_or_else(|err| {
        panic!(
            "expected valid JSON on stdout for args {args:?} (exit {code}): {err}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        )
    });
    (code, val, stderr)
}

fn write_json_file(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    let text = serde_json::to_string_pretty(value).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn signed_mesh_volume(positions: &[[f64; 3]], indices: &[u32]) -> f64 {
    let mut sum = 0.0;
    for tri in indices.chunks_exact(3) {
        let a = positions[tri[0] as usize];
        let b = positions[tri[1] as usize];
        let c = positions[tri[2] as usize];
        let cross = [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ];
        sum += a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2];
    }
    sum / 6.0
}

fn pick_free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("get local addr")
}

fn wait_for_health(base_url: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let url = format!("{base_url}/health");
    while Instant::now() < deadline {
        if let Ok(resp) = ureq::get(&url).call() {
            if resp.status() == 200 {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("server at {url} did not become healthy within {timeout:?}");
}

fn read_mcp_response(
    reader: &mut BufReader<std::process::ChildStdout>,
    all_lines: &mut Vec<String>,
) -> Value {
    let mut line = String::new();
    let n = reader.read_line(&mut line).expect("read MCP stdout line");
    assert!(n > 0, "unexpected EOF from MCP stdout");
    let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
    all_lines.push(trimmed.to_owned());
    let val: Value = serde_json::from_str(trimmed)
        .unwrap_or_else(|err| panic!("non-JSON line on MCP stdout: {err}\nline: {trimmed:?}"));
    assert_eq!(val["jsonrpc"], "2.0");
    val
}

fn send_mcp_request(stdin: &mut std::process::ChildStdin, payload: &Value) {
    let line = serde_json::to_string(payload).unwrap();
    writeln!(stdin, "{line}").expect("write MCP stdin");
    stdin.flush().expect("flush MCP stdin");
}

#[test]
fn cli_two_storey_house_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("house.db");
    let db_str = db_path.to_str().unwrap();
    let fixture = fixture_path();
    assert!(fixture.exists(), "fixture missing at {}", fixture.display());
    let fixture_str = fixture.to_str().unwrap();

    // 1. `schema` must work without creating the SQLite DB file
    let (code, schema_val, _) = run_bimbo_json(&["--db", db_str, "schema"]);
    assert_eq!(code, 0);
    assert!(schema_val["model"].is_object());
    assert!(schema_val["entity"].is_object());
    assert!(schema_val["patch"].is_object());
    assert!(schema_val["intent"].is_object());
    assert!(
        !db_path.exists(),
        "`bimbo schema` must not create the database file"
    );

    // 2. `init`
    let (code, init_val, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--name",
        "Two-Storey Demo",
        "--id",
        "house-1",
    ]);
    assert_eq!(code, 0);
    assert_eq!(init_val["id"], "house-1");
    assert_eq!(init_val["revision"], 0);
    assert!(db_path.exists());

    // 3. `plan` dry-run (must not advance revision)
    let (code, plan_val, _) =
        run_bimbo_json(&["--db", db_str, "plan", "house-1", "--file", fixture_str]);
    assert_eq!(code, 0);
    assert_eq!(plan_val["createdIds"].as_array().unwrap().len(), 40);
    assert_eq!(plan_val["updatedIds"].as_array().unwrap().len(), 1);
    assert!(plan_val["diagnostics"].as_array().unwrap().is_empty());

    let (code, info_before, _) = run_bimbo_json(&["--db", db_str, "info", "house-1"]);
    assert_eq!(code, 0);
    assert_eq!(info_before["revision"], 0);

    // 4. `commit` of examples/two-storey-house.intent.json
    let (code, commit_val, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "house-1",
        "--base-rev",
        "0",
        "--file",
        fixture_str,
    ]);
    assert_eq!(code, 0);
    assert_eq!(commit_val["commit"]["status"], "committed");
    assert_eq!(commit_val["commit"]["changeSet"]["revision"], 1);
    let ref_map = &commit_val["compiled"]["refMap"];
    let storey_1_id = ref_map["$storey_1"].as_str().unwrap().to_owned();
    let storey_2_id = ref_map["$storey_2"].as_str().unwrap().to_owned();
    let gf_south_wall_id = ref_map["$w_gf_south"].as_str().unwrap().to_owned();

    // 5. `info`
    let (code, info_val, _) = run_bimbo_json(&["--db", db_str, "info", "house-1"]);
    assert_eq!(code, 0);
    assert_eq!(info_val["revision"], 1);
    let counts = &info_val["countsByType"];
    assert_eq!(counts["Site"], 1);
    assert_eq!(counts["Material"], 3);
    assert_eq!(counts["AssemblyType"], 4);
    assert_eq!(counts["Building"], 1);
    assert_eq!(counts["GridAxis"], 6);
    assert_eq!(counts["Storey"], 2);
    assert_eq!(counts["Wall"], 10);
    assert_eq!(counts["Opening"], 7);
    assert_eq!(counts["Slab"], 3);
    assert_eq!(counts["Space"], 4);

    // 6. `query --compact`
    let (code, query_val, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "house-1",
        "--types",
        "Wall",
        "--compact",
    ]);
    assert_eq!(code, 0);
    assert_eq!(query_val["total"], 10);
    let items = query_val["items"].as_array().unwrap();
    assert_eq!(items.len(), 10);
    for item in items {
        assert_eq!(item["type"], "Wall");
        assert!(item["id"].is_string());
        assert!(item["name"].is_string());
        assert!(item["parent"].is_string());
        assert!(item["typeId"].is_string());
        assert!(item["aabb"].is_object());
    }

    // 7. `inspect`
    let (code, inspect_val, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "inspect",
        "house-1",
        &gf_south_wall_id,
        "--parent",
        "--children",
        "--type",
    ]);
    assert_eq!(code, 0);
    assert_eq!(inspect_val["entity"]["id"], gf_south_wall_id);
    assert_eq!(inspect_val["parent"]["id"], storey_1_id);
    assert_eq!(inspect_val["children"].as_array().unwrap().len(), 2);
    assert_eq!(inspect_val["typeEntity"]["name"], "Exterior Wall 300mm");

    // 8. `check`
    let (code, check_val, _) = run_bimbo_json(&["--db", db_str, "check", "house-1"]);
    assert_eq!(code, 0);
    assert_eq!(check_val["revision"], 1);
    assert!(
        check_val["diagnostics"].as_array().unwrap().is_empty(),
        "expected clean diagnostics for two-storey house, got: {check_val}"
    );

    // 9. `export` -> `import` round-trip
    let export_path = tmp.path().join("house-export.bim.json");
    let export_str = export_path.to_str().unwrap();
    let export_out = run_bimbo(&["--db", db_str, "export", "house-1", "--out", export_str]);
    assert_eq!(export_out.status.code(), Some(0));
    assert!(export_path.exists());

    let (code, import_val, _) =
        run_bimbo_json(&["--db", db_str, "import", export_str, "--id", "house-copy"]);
    assert_eq!(code, 0);
    assert_eq!(import_val["id"], "house-copy");

    let (code, orig_model, _) = run_bimbo_json(&["--db", db_str, "export", "house-1"]);
    assert_eq!(code, 0);
    let (code, copy_model, _) = run_bimbo_json(&["--db", db_str, "export", "house-copy"]);
    assert_eq!(code, 0);
    assert_eq!(orig_model["format"], "bimbo");
    assert_eq!(orig_model["version"], bimbo_schema::BIMBO_VERSION);
    assert_eq!(orig_model["entities"], copy_model["entities"]);
    assert_eq!(orig_model["roots"], copy_model["roots"]);

    // 10. `svg` for both storeys
    for (storey_id, expected_label) in [
        (&storey_1_id, "Ground Floor"),
        (&storey_2_id, "Second Floor"),
    ] {
        let out = run_bimbo(&["--db", db_str, "svg", "house-1", storey_id]);
        assert_eq!(out.status.code(), Some(0));
        let svg = String::from_utf8(out.stdout).unwrap();
        let trimmed = svg.trim();
        assert!(
            trimmed.starts_with("<svg "),
            "SVG for {expected_label} must start with <svg"
        );
        assert!(
            trimmed.ends_with("</svg>"),
            "SVG for {expected_label} must end with </svg>"
        );
        assert!(
            trimmed.contains(expected_label),
            "SVG should contain storey name '{expected_label}'"
        );
    }

    // 11. `render-plan` mesh sanity + opening cutouts verification
    let out = run_bimbo(&["--db", db_str, "render-plan", "house-1", "--spaces"]);
    assert_eq!(out.status.code(), Some(0));
    let plan: RenderPlan = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan.revision, 1);
    assert!(plan.world_aabb.is_some());
    assert_eq!(plan.lines.len(), 6);

    let mut wall_meshes = 0usize;
    let mut opening_meshes = 0usize;
    let mut slab_meshes = 0usize;
    let mut space_meshes = 0usize;
    let mut gf_south_wall_volume = None;

    for mesh in &plan.meshes {
        assert!(
            !mesh.positions.is_empty(),
            "empty positions on {}",
            mesh.entity_id
        );
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert!(!mesh.indices.is_empty());
        assert_eq!(mesh.indices.len() % 3, 0);

        for p in &mesh.positions {
            assert!(p[0].is_finite() && p[1].is_finite() && p[2].is_finite());
        }
        for n in &mesh.normals {
            assert!(n[0].is_finite() && n[1].is_finite() && n[2].is_finite());
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!(
                (len - 1.0).abs() < 1e-4,
                "normal must be unit length on {}, got {len}",
                mesh.entity_id
            );
        }
        for &idx in &mesh.indices {
            assert!(
                (idx as usize) < mesh.positions.len(),
                "index {idx} out of bounds on {}",
                mesh.entity_id
            );
        }

        match mesh.entity_type {
            EntityType::Wall => {
                wall_meshes += 1;
                if mesh.entity_id == gf_south_wall_id {
                    gf_south_wall_volume = Some(signed_mesh_volume(&mesh.positions, &mesh.indices));
                }
            }
            EntityType::Opening => opening_meshes += 1,
            EntityType::Slab => slab_meshes += 1,
            EntityType::Space => space_meshes += 1,
            _ => {}
        }
    }

    assert_eq!(wall_meshes, 10);
    assert_eq!(opening_meshes, 7);
    assert_eq!(slab_meshes, 3);
    assert_eq!(space_meshes, 4);

    // GF South Wall: 10.0m * 3.0m * 0.30m = 9.0 m³ gross
    // Cutouts: Front Door (1.0 * 2.1 = 2.1 m²) + GF South Window (1.8 * 1.4 = 2.52 m²) = 4.62 m²
    // Net expected solid volume = (30.0 - 4.62) * 0.30 = 7.614 m³
    let actual_vol = gf_south_wall_volume.expect("GF South Wall mesh missing");
    let expected_vol = (10.0 * 3.0 - 1.0 * 2.1 - 1.8 * 1.4) * 0.30;
    assert!(
        (actual_vol - expected_vol).abs() < 1e-4,
        "expected wall volume with cutouts {expected_vol}, got {actual_vol}"
    );
}

#[test]
fn cli_idempotency_replay_and_conflict() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("idemp.db");
    let db_str = db_path.to_str().unwrap();

    let (code, _, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--name",
        "Idemp Test",
        "--id",
        "doc-idemp",
    ]);
    assert_eq!(code, 0);

    let intent_a = write_json_file(
        tmp.path(),
        "intent-a.json",
        &json!({
            "type": "createMaterial",
            "name": "Concrete",
            "category": "concrete",
            "color": "#BFBFBF",
            "opacity": 1.0
        }),
    );
    let intent_b = write_json_file(
        tmp.path(),
        "intent-b.json",
        &json!({
            "type": "createMaterial",
            "name": "Brick",
            "category": "brick",
            "color": "#B55239",
            "opacity": 1.0
        }),
    );

    // First commit with --request-id fixed-1
    let (code, first, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-idemp",
        "--base-rev",
        "0",
        "--request-id",
        "fixed-1",
        "--file",
        intent_a.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(first["commit"]["status"], "committed");
    assert_eq!(first["commit"]["changeSet"]["revision"], 1);

    // Exact replay with --request-id fixed-1 -> exit 0, same revision 1
    let (code, replay, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-idemp",
        "--base-rev",
        "0",
        "--request-id",
        "fixed-1",
        "--file",
        intent_a.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(replay["commit"]["status"], "committed");
    assert_eq!(replay["commit"]["changeSet"]["revision"], 1);

    let (code, info, _) = run_bimbo_json(&["--db", db_str, "info", "doc-idemp"]);
    assert_eq!(code, 0);
    assert_eq!(info["revision"], 1);
    assert_eq!(info["countsByType"]["Material"], 1);

    // Different intent with same --request-id fixed-1 -> exit 3 (Rejected / requestIdConflict)
    let (code, conflict, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-idemp",
        "--base-rev",
        "0",
        "--request-id",
        "fixed-1",
        "--file",
        intent_b.to_str().unwrap(),
    ]);
    assert_eq!(code, 3);
    assert_eq!(conflict["status"], "rejected");
    assert_eq!(conflict["code"], "REQUEST_ID_CONFLICT");
}

#[test]
fn cli_cas_conflict_returns_exit_code_2() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("cas.db");
    let db_str = db_path.to_str().unwrap();

    let (code, _, _) = run_bimbo_json(&[
        "--db", db_str, "init", "--name", "CAS Test", "--id", "doc-cas",
    ]);
    assert_eq!(code, 0);

    let intent_1 = write_json_file(
        tmp.path(),
        "b1.json",
        &json!({ "type": "createBuilding", "name": "Building A" }),
    );
    let intent_2 = write_json_file(
        tmp.path(),
        "b2.json",
        &json!({ "type": "createBuilding", "name": "Building B" }),
    );

    let (code, c1, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-cas",
        "--base-rev",
        "0",
        "--file",
        intent_1.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(c1["commit"]["changeSet"]["revision"], 1);

    // Stale --base-rev 0 -> exit code 2
    let (code, stale, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-cas",
        "--base-rev",
        "0",
        "--file",
        intent_2.to_str().unwrap(),
    ]);
    assert_eq!(code, 2);
    assert_eq!(stale["status"], "conflict");
    assert_eq!(stale["currentRevision"], 1);
}

#[test]
fn cli_undo_redo_monotonic_revisions_and_entity_counts() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("undo.db");
    let db_str = db_path.to_str().unwrap();

    let (code, _, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--name",
        "Undo Test",
        "--id",
        "doc-undo",
    ]);
    assert_eq!(code, 0);

    let mat_intent = write_json_file(
        tmp.path(),
        "mat.json",
        &json!({
            "type": "createMaterial",
            "name": "Steel",
            "category": "steel",
            "color": "#778899",
            "opacity": 1.0
        }),
    );
    let bldg_intent = write_json_file(
        tmp.path(),
        "bldg.json",
        &json!({ "type": "createBuilding", "name": "Main Hall" }),
    );

    // Commit 1 -> rev 1
    let (code, r1, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-undo",
        "--base-rev",
        "0",
        "--file",
        mat_intent.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(r1["commit"]["changeSet"]["revision"], 1);

    // Commit 2 -> rev 2
    let (code, r2, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "doc-undo",
        "--base-rev",
        "1",
        "--file",
        bldg_intent.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(r2["commit"]["changeSet"]["revision"], 2);

    // Undo commit 2 -> rev 3
    let (code, u1, _) = run_bimbo_json(&["--db", db_str, "undo", "doc-undo", "--base-rev", "2"]);
    assert_eq!(code, 0);
    assert_eq!(u1["status"], "committed");
    assert_eq!(u1["changeSet"]["revision"], 3);
    assert_eq!(u1["changeSet"]["kind"], "undo");

    let (code, info_u1, _) = run_bimbo_json(&["--db", db_str, "info", "doc-undo"]);
    assert_eq!(code, 0);
    assert_eq!(info_u1["revision"], 3);
    assert_eq!(info_u1["countsByType"]["Material"], 1);
    assert!(info_u1["countsByType"].get("Building").is_none());

    // Undo commit 1 -> rev 4
    let (code, u2, _) = run_bimbo_json(&["--db", db_str, "undo", "doc-undo", "--base-rev", "3"]);
    assert_eq!(code, 0);
    assert_eq!(u2["changeSet"]["revision"], 4);

    let (code, info_u2, _) = run_bimbo_json(&["--db", db_str, "info", "doc-undo"]);
    assert_eq!(code, 0);
    assert_eq!(info_u2["revision"], 4);
    assert_eq!(info_u2["countsByType"]["Site"], 1);
    assert!(info_u2["countsByType"].get("Material").is_none());

    // Redo commit 1 -> rev 5
    let (code, rd1, _) = run_bimbo_json(&["--db", db_str, "redo", "doc-undo", "--base-rev", "4"]);
    assert_eq!(code, 0);
    assert_eq!(rd1["changeSet"]["revision"], 5);
    assert_eq!(rd1["changeSet"]["kind"], "redo");

    let (code, info_rd1, _) = run_bimbo_json(&["--db", db_str, "info", "doc-undo"]);
    assert_eq!(code, 0);
    assert_eq!(info_rd1["revision"], 5);
    assert_eq!(info_rd1["countsByType"]["Material"], 1);
    assert!(info_rd1["countsByType"].get("Building").is_none());

    // Redo commit 2 -> rev 6
    let (code, rd2, _) = run_bimbo_json(&["--db", db_str, "redo", "doc-undo", "--base-rev", "5"]);
    assert_eq!(code, 0);
    assert_eq!(rd2["changeSet"]["revision"], 6);

    let (code, info_rd2, _) = run_bimbo_json(&["--db", db_str, "info", "doc-undo"]);
    assert_eq!(code, 0);
    assert_eq!(info_rd2["revision"], 6);
    assert_eq!(info_rd2["countsByType"]["Material"], 1);
    assert_eq!(info_rd2["countsByType"]["Building"], 1);

    // Revision log is strictly monotonic 1..=6
    let (code, log_val, _) = run_bimbo_json(&["--db", db_str, "log", "doc-undo"]);
    assert_eq!(code, 0);
    let revs: Vec<u64> = log_val
        .as_array()
        .unwrap()
        .iter()
        .map(|rec| rec["revision"].as_u64().unwrap())
        .collect();
    assert_eq!(revs, vec![1, 2, 3, 4, 5, 6]);
}

#[tokio::test]
async fn live_server_ws_and_mcp_http_flow() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("live.db");
    let engine = Arc::new(BimEngine::open_sqlite(&db_path).unwrap());
    let addr = pick_free_addr();
    let base_url = format!("http://{addr}");
    let ws_url = format!("ws://{addr}/ws");

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_handle = tokio::spawn(async move {
        bimbo_server::serve_with_shutdown(engine, addr, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });

    let base_url_for_health = base_url.clone();
    tokio::task::spawn_blocking(move || {
        wait_for_health(&base_url_for_health, Duration::from_secs(5));
    })
    .await
    .unwrap();

    // Run blocking stdio MCP + sync tungstenite WS interaction in spawn_blocking so we never
    // block the tokio runtime serving HTTP/WS requests.
    let ws_and_mcp_result = tokio::task::spawn_blocking(move || {
        let mut child = Command::new(bimbo_bin())
            .args(["mcp", "--server", &base_url])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn bimbo mcp --server");

        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut stdout_lines = Vec::new();

        // 1. initialize
        send_mcp_request(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "e2e", "version": "0.1" }
                }
            }),
        );
        let init_resp = read_mcp_response(&mut reader, &mut stdout_lines);
        assert_eq!(init_resp["id"], 1);
        assert_eq!(init_resp["result"]["protocolVersion"], "2024-11-05");

        // 2. doc_create via MCP
        send_mcp_request(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "doc_create",
                    "arguments": { "id": "live-doc", "name": "Live House" }
                }
            }),
        );
        let create_resp = read_mcp_response(&mut reader, &mut stdout_lines);
        assert_eq!(create_resp["id"], 2);
        assert_eq!(create_resp["result"]["isError"], false);

        // 3. Connect WebSocket subscriber and subscribe to live-doc
        let (mut ws, _) = tungstenite::connect(&ws_url).expect("connect to /ws");
        if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = ws.get_ref() {
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        ws.send(WsMsg::Text(
            json!({ "type": "subscribe", "docId": "live-doc" })
                .to_string()
                .into(),
        ))
        .expect("send WS subscribe");
        let snap_msg = ws.read().expect("read WS snapshot");
        let snap_json: Value = serde_json::from_str(snap_msg.to_text().unwrap()).unwrap();
        assert_eq!(snap_json["type"], "snapshot");
        assert_eq!(snap_json["docId"], "live-doc");
        assert_eq!(snap_json["model"]["revision"], 0);

        // 4. commit_intent via MCP -> verify WS receives changeSet rev 1 in real time
        send_mcp_request(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "commit_intent",
                    "arguments": {
                        "docId": "live-doc",
                        "baseRevision": 0,
                        "intent": {
                            "type": "batch",
                            "items": [
                                {
                                    "as": "$mat",
                                    "intent": {
                                        "type": "createMaterial",
                                        "name": "Concrete",
                                        "category": "concrete",
                                        "color": "#BFBFBF",
                                        "opacity": 1.0
                                    }
                                },
                                {
                                    "as": "$bldg",
                                    "intent": {
                                        "type": "createBuilding",
                                        "name": "Live Villa"
                                    }
                                }
                            ]
                        }
                    }
                }
            }),
        );
        let commit_resp = read_mcp_response(&mut reader, &mut stdout_lines);
        assert_eq!(commit_resp["id"], 3);
        assert_eq!(commit_resp["result"]["isError"], false);

        let cs1_msg = ws.read().expect("read WS changeSet 1");
        let cs1_json: Value = serde_json::from_str(cs1_msg.to_text().unwrap()).unwrap();
        assert_eq!(cs1_json["type"], "changeSet");
        assert_eq!(cs1_json["docId"], "live-doc");
        assert_eq!(cs1_json["changeSet"]["revision"], 1);
        assert_eq!(cs1_json["changeSet"]["kind"], "commit");

        send_mcp_request(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0", "id": 31, "method": "tools/call",
                "params": { "name": "coordination", "arguments": { "docId": "live-doc" } }
            }),
        );
        let schedules = read_mcp_response(&mut reader, &mut stdout_lines);
        assert_eq!(schedules["result"]["isError"], false);
        let report: Value =
            serde_json::from_str(schedules["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(
            report,
            json!({ "revision": 1, "rooms": [], "systems": [], "structuralIds": [], "equipment": [] })
        );

        // 5. undo via MCP -> verify WS receives changeSet rev 2 in real time
        send_mcp_request(
            &mut stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "undo",
                    "arguments": {
                        "docId": "live-doc",
                        "baseRevision": 1
                    }
                }
            }),
        );
        let undo_resp = read_mcp_response(&mut reader, &mut stdout_lines);
        assert_eq!(undo_resp["id"], 4);
        assert_eq!(undo_resp["result"]["isError"], false);

        let cs2_msg = ws.read().expect("read WS changeSet 2");
        let cs2_json: Value = serde_json::from_str(cs2_msg.to_text().unwrap()).unwrap();
        assert_eq!(cs2_json["type"], "changeSet");
        assert_eq!(cs2_json["docId"], "live-doc");
        assert_eq!(cs2_json["changeSet"]["revision"], 2);
        assert_eq!(cs2_json["changeSet"]["kind"], "undo");

        let _ = ws.close(None);

        // 6. Close stdin -> verify clean exit and ZERO non-JSON trailing bytes on stdout
        drop(stdin);
        let mut trailing = String::new();
        reader.read_line(&mut trailing).unwrap();
        assert!(
            trailing.is_empty(),
            "unexpected trailing stdout after EOF: {trailing:?}"
        );
        let status = child.wait().expect("wait for bimbo mcp");
        assert!(status.success(), "bimbo mcp exited with {status}");
        assert_eq!(stdout_lines.len(), 5);
    })
    .await;

    let _ = shutdown_tx.send(());
    let server_res = tokio::time::timeout(Duration::from_secs(5), server_handle)
        .await
        .expect("server shutdown timeout")
        .expect("server task join");
    assert!(server_res.is_ok(), "server returned error: {server_res:?}");
    ws_and_mcp_result.unwrap();
}

#[test]
fn direct_sqlite_mcp_mode_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("mcp-local.db");
    let db_str = db_path.to_str().unwrap();
    let house_intent: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture_path()).unwrap()).unwrap();

    let mut child = Command::new(bimbo_bin())
        .args(["--db", db_str, "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn bimbo mcp --db");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut stdout_lines = Vec::new();

    // 1. initialize
    send_mcp_request(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "e2e-local", "version": "0.1" }
            }
        }),
    );
    let init = read_mcp_response(&mut reader, &mut stdout_lines);
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init["result"]["serverInfo"]["name"], "bimbo");

    // notification produces no output
    send_mcp_request(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    );

    // 2. tools/list -> 19 tools
    send_mcp_request(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    );
    let list = read_mcp_response(&mut reader, &mut stdout_lines);
    assert_eq!(list["id"], 2);
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 19);

    // 3. doc_create
    send_mcp_request(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "doc_create",
                "arguments": { "id": "local-house", "name": "Local MCP House" }
            }
        }),
    );
    let created = read_mcp_response(&mut reader, &mut stdout_lines);
    assert_eq!(created["id"], 3);
    assert_eq!(created["result"]["isError"], false);

    // 4. commit_intent (full two-storey house fixture)
    send_mcp_request(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "commit_intent",
                "arguments": {
                    "docId": "local-house",
                    "baseRevision": 0,
                    "intent": house_intent
                }
            }
        }),
    );
    let committed = read_mcp_response(&mut reader, &mut stdout_lines);
    assert_eq!(committed["id"], 4);
    assert_eq!(committed["result"]["isError"], false);
    let commit_body: Value =
        serde_json::from_str(committed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(commit_body["commit"]["status"], "committed");
    assert_eq!(commit_body["commit"]["changeSet"]["revision"], 1);
    let storey_1_id = commit_body["compiled"]["refMap"]["$storey_1"]
        .as_str()
        .unwrap()
        .to_owned();

    // 5. render_storey_svg
    send_mcp_request(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "render_storey_svg",
                "arguments": {
                    "docId": "local-house",
                    "storeyId": storey_1_id,
                    "widthPx": 1000,
                    "heightPx": 800
                }
            }
        }),
    );
    let svg_resp = read_mcp_response(&mut reader, &mut stdout_lines);
    assert_eq!(svg_resp["id"], 5);
    assert_eq!(svg_resp["result"]["isError"], false);
    let svg_text = svg_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(svg_text.starts_with("<svg "));
    assert!(svg_text.ends_with("</svg>"));
    assert!(svg_text.contains("Ground Floor"));

    // 6. Clean EOF exit and zero non-JSON stdout lines
    drop(stdin);
    let mut trailing = String::new();
    reader.read_line(&mut trailing).unwrap();
    assert!(
        trailing.is_empty(),
        "unexpected trailing stdout after EOF: {trailing:?}"
    );
    let status = child.wait().expect("wait for bimbo mcp --db");
    assert!(status.success(), "bimbo mcp --db exited with {status}");
    assert_eq!(stdout_lines.len(), 5);
}

#[test]
fn cli_migrate_legacy_v01_import_render_and_svg() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("migrate.db");
    let db_str = db_path.to_str().unwrap();
    let legacy_path = legacy_v01_fixture_path();
    assert!(
        legacy_path.exists(),
        "legacy fixture missing at {}",
        legacy_path.display()
    );
    let legacy_str = legacy_path.to_str().unwrap();

    let migrated_path = tmp.path().join("migrated-v02.bimbo.json");
    let migrated_str = migrated_path.to_str().unwrap();

    // 1. `bimbo migrate <in.json> <out.json>`
    let out = run_bimbo(&["migrate", legacy_str, migrated_str]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "migrate stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(migrated_path.exists());

    let migrated_val: Value =
        serde_json::from_str(&std::fs::read_to_string(&migrated_path).unwrap()).unwrap();
    assert_eq!(migrated_val["format"], "bimbo");
    assert_eq!(migrated_val["version"], bimbo_schema::BIMBO_VERSION);
    assert_eq!(migrated_val["entities"]["wt:ext"]["type"], "AssemblyType");
    assert_eq!(migrated_val["entities"]["wt:ext"]["usage"], "wall");
    assert_eq!(migrated_val["entities"]["st:floor"]["type"], "AssemblyType");
    assert_eq!(migrated_val["entities"]["st:floor"]["usage"], "slab");
    assert_eq!(migrated_val["entities"]["wall:s"]["curve"]["kind"], "line");
    assert_eq!(
        migrated_val["entities"]["open:door"]["placement"]["host"],
        "wall"
    );

    // 2. Import migrated v0.2.0 file
    let (code, imp1, _) =
        run_bimbo_json(&["--db", db_str, "import", migrated_str, "--id", "legacy-mig"]);
    assert_eq!(code, 0);
    assert_eq!(imp1["id"], "legacy-mig");

    // 3. Direct import --migrate on legacy v0.1.0 file
    let (code, imp2, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "import",
        legacy_str,
        "--id",
        "legacy-direct",
        "--migrate",
    ]);
    assert_eq!(code, 0);
    assert_eq!(imp2["id"], "legacy-direct");

    // 4. Render SVG and RenderPlan
    let svg_out = run_bimbo(&["--db", db_str, "svg", "legacy-mig", "storey:1"]);
    assert_eq!(svg_out.status.code(), Some(0));
    let svg_text = String::from_utf8(svg_out.stdout).unwrap();
    assert!(svg_text.trim().starts_with("<svg "));
    assert!(svg_text.contains("Ground Floor"));
    assert!(svg_text.trim().ends_with("</svg>"));

    let rp_out = run_bimbo(&["--db", db_str, "render-plan", "legacy-mig", "--spaces"]);
    assert_eq!(rp_out.status.code(), Some(0));
    let plan: RenderPlan = serde_json::from_slice(&rp_out.stdout).unwrap();
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Wall));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Slab));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Space));
    for mesh in &plan.meshes {
        assert!(!mesh.positions.is_empty());
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert!(!mesh.indices.is_empty());
        for p in &mesh.positions {
            assert!(p[0].is_finite() && p[1].is_finite() && p[2].is_finite());
        }
        for n in &mesh.normals {
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 1e-4);
        }
    }
}

#[test]
fn cli_multi_section_building_v02_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("multi-section.db");
    let db_str = db_path.to_str().unwrap();
    let fixture = multi_section_fixture_path();
    assert!(fixture.exists(), "fixture missing at {}", fixture.display());
    let fixture_str = fixture.to_str().unwrap();

    // 1. Init and commit multi-section building fixture
    let (code, _, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--name",
        "Multi-Section Complex",
        "--id",
        "msb-1",
    ]);
    assert_eq!(code, 0);

    let (code, commit_val, stderr) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "msb-1",
        "--base-rev",
        "0",
        "--file",
        fixture_str,
    ]);
    assert_eq!(code, 0, "commit stderr: {stderr}");
    assert_eq!(commit_val["commit"]["status"], "committed");
    assert_eq!(commit_val["commit"]["changeSet"]["revision"], 1);
    let ref_map = &commit_val["compiled"]["refMap"];
    let sec_1_id = ref_map["$sec_1"].as_str().unwrap().to_owned();
    let s1_l1_id = ref_map["$s1_l1"].as_str().unwrap().to_owned();
    let s1_l2_id = ref_map["$s1_l2"].as_str().unwrap().to_owned();
    let s1_roof_lvl_id = ref_map["$s1_roof_lvl"].as_str().unwrap().to_owned();
    let s2_l1_id = ref_map["$s2_l1"].as_str().unwrap().to_owned();
    let slab_l1_id = ref_map["$s1_slab_l1"].as_str().unwrap().to_owned();
    let slab_l2_id = ref_map["$s1_slab_l2"].as_str().unwrap().to_owned();
    let wall_curved_id = ref_map["$s1_wall_curved"].as_str().unwrap().to_owned();
    let zone_id = ref_map["$zone_apt_1"].as_str().unwrap().to_owned();

    // 2. Verify summary & section/zone counts
    let (code, info_val, _) = run_bimbo_json(&["--db", db_str, "info", "msb-1"]);
    assert_eq!(code, 0);
    assert_eq!(info_val["sectionCount"], 2);
    assert_eq!(info_val["zoneCount"], 1);
    let counts = &info_val["countsByType"];
    assert_eq!(counts["Section"], 2);
    assert_eq!(counts["Zone"], 1);
    assert_eq!(counts["CurtainWall"], 1);
    assert_eq!(counts["Roof"], 1);
    assert_eq!(counts["Stair"], 1);
    assert_eq!(counts["Railing"], 1);
    assert_eq!(counts["Shaft"], 1);
    assert_eq!(counts["Column"], 1);
    assert_eq!(counts["Member"], 1);
    assert_eq!(counts["Footing"], 1);

    // 3. Test v0.2 CLI query flags: --section-id, --zone-id, --mark, --structural-only
    let (code, q_sec, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "msb-1",
        "--section-id",
        &sec_1_id,
        "--structural-only",
        "--compact",
    ]);
    assert_eq!(code, 0);
    assert!(q_sec["total"].as_u64().unwrap() >= 8);

    let (code, q_zone, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "msb-1",
        "--zone-id",
        &zone_id,
        "--compact",
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_zone["total"], 2);

    let (code, q_mark, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "msb-1",
        "--mark",
        "W-ARC",
        "--compact",
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_mark["total"], 1);
    assert_eq!(q_mark["items"][0]["id"], wall_curved_id);

    let (code, q_new_types, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "msb-1",
        "--types",
        "Column,Member,Footing,CurtainWall,Roof,Stair,Railing,Shaft",
        "--compact",
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_new_types["total"], 8);

    // 4. `resizeStorey` (cascadeAbove) -> rev 2
    let resize_file = write_json_file(
        tmp.path(),
        "resize.json",
        &json!({
            "type": "resizeStorey",
            "storeyId": s1_l1_id,
            "newHeight": 3.6,
            "mode": "cascadeAbove"
        }),
    );
    let (code, resize_val, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "msb-1",
        "--base-rev",
        "1",
        "--file",
        resize_file.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(resize_val["commit"]["changeSet"]["revision"], 2);

    let (code, l2_insp, _) = run_bimbo_json(&["--db", db_str, "inspect", "msb-1", &s1_l2_id]);
    assert_eq!(code, 0);
    assert!((l2_insp["entity"]["elevation"].as_f64().unwrap() - 3.6).abs() < 1e-6);

    let (code, roof_lvl_insp, _) =
        run_bimbo_json(&["--db", db_str, "inspect", "msb-1", &s1_roof_lvl_id]);
    assert_eq!(code, 0);
    assert!((roof_lvl_insp["entity"]["elevation"].as_f64().unwrap() - 6.6).abs() < 1e-6);

    // 5. `check`
    let (code, check_val, _) = run_bimbo_json(&["--db", db_str, "check", "msb-1"]);
    assert_eq!(code, 0);
    assert_eq!(check_val["revision"], 2);
    assert!(check_val["diagnostics"].is_array());

    // 6. `render-plan --spaces`: verify all entity meshes + shaft cutouts + finite normals
    let rp_out = run_bimbo(&["--db", db_str, "render-plan", "msb-1", "--spaces"]);
    assert_eq!(rp_out.status.code(), Some(0));
    let plan: RenderPlan = serde_json::from_slice(&rp_out.stdout).unwrap();
    assert_eq!(plan.revision, 2);

    let mut seen_types = std::collections::BTreeSet::new();
    for mesh in &plan.meshes {
        assert!(!mesh.positions.is_empty(), "empty mesh: {}", mesh.entity_id);
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert!(!mesh.indices.is_empty());
        assert_eq!(mesh.indices.len() % 3, 0);
        for p in &mesh.positions {
            assert!(p[0].is_finite() && p[1].is_finite() && p[2].is_finite());
        }
        for n in &mesh.normals {
            assert!(n[0].is_finite() && n[1].is_finite() && n[2].is_finite());
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!(
                (len - 1.0).abs() < 1e-4,
                "non-unit normal on {}",
                mesh.entity_id
            );
        }
        seen_types.insert(format!("{:?}", mesh.entity_type));

        if mesh.entity_id == slab_l1_id || mesh.entity_id == slab_l2_id {
            // Gross slab is 12*10*0.22 = 26.4 m³; 2x2m shaft cuts 0.88 m³ -> ~25.52 m³
            let vol = signed_mesh_volume(&mesh.positions, &mesh.indices);
            assert!(
                (vol - (12.0 * 10.0 - 4.0) * 0.22).abs() < 1e-3,
                "expected shaft-cut slab volume ~25.52, got {vol} on {}",
                mesh.entity_id
            );
        }
    }
    for expected in [
        "Wall",
        "Opening",
        "Slab",
        "Roof",
        "CurtainWall",
        "Stair",
        "Railing",
        "Column",
        "Member",
        "Footing",
        "Space",
    ] {
        assert!(
            seen_types.contains(expected),
            "missing rendered mesh type '{expected}' in {seen_types:?}"
        );
    }

    // 7. `svg` for storeys in both sections
    for (sid, label) in [(&s1_l1_id, "S1 Level 1"), (&s2_l1_id, "S2 Level 1")] {
        let svg_out = run_bimbo(&["--db", db_str, "svg", "msb-1", sid]);
        assert_eq!(svg_out.status.code(), Some(0));
        let svg = String::from_utf8(svg_out.stdout).unwrap();
        assert!(svg.trim().starts_with("<svg "));
        assert!(svg.contains(label));
        assert!(svg.trim().ends_with("</svg>"));
    }

    // 8. `undo` -> rev 3 restores height 3.0, `redo` -> rev 4 restores height 3.6
    let (code, undo_val, _) = run_bimbo_json(&["--db", db_str, "undo", "msb-1", "--base-rev", "2"]);
    assert_eq!(code, 0);
    assert_eq!(undo_val["changeSet"]["revision"], 3);
    let (code, l1_after_undo, _) = run_bimbo_json(&["--db", db_str, "inspect", "msb-1", &s1_l1_id]);
    assert_eq!(code, 0);
    assert!((l1_after_undo["entity"]["height"].as_f64().unwrap() - 3.0).abs() < 1e-6);

    let (code, redo_val, _) = run_bimbo_json(&["--db", db_str, "redo", "msb-1", "--base-rev", "3"]);
    assert_eq!(code, 0);
    assert_eq!(redo_val["changeSet"]["revision"], 4);
    let (code, l1_after_redo, _) = run_bimbo_json(&["--db", db_str, "inspect", "msb-1", &s1_l1_id]);
    assert_eq!(code, 0);
    assert!((l1_after_redo["entity"]["height"].as_f64().unwrap() - 3.6).abs() < 1e-6);
}

#[test]
fn cli_asset_put_get_gc_and_family_opening_e2e() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("assets-fam.db");
    let db_str = db_path.to_str().unwrap();

    // Minimal valid GLB header blobs
    let chair_glb = b"glTF\x02\x00\x00\x00\x20\x00\x00\x00chair-glb-fixture";
    let door_glb = b"glTF\x02\x00\x00\x00\x1f\x00\x00\x00door-glb-fixture!";
    let unused_glb = b"glTF\x02\x00\x00\x00\x21\x00\x00\x00unused-glb-binary";

    let chair_glb_path = tmp.path().join("chair.glb");
    let door_glb_path = tmp.path().join("door.glb");
    let unused_glb_path = tmp.path().join("unused.glb");
    std::fs::write(&chair_glb_path, chair_glb).unwrap();
    std::fs::write(&door_glb_path, door_glb).unwrap();
    std::fs::write(&unused_glb_path, unused_glb).unwrap();

    // 1. `bimbo asset put`
    let (code, put_chair, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "asset",
        "put",
        chair_glb_path.to_str().unwrap(),
        "--format",
        "glb",
    ]);
    assert_eq!(code, 0);
    let chair_sha = put_chair["sha256"].as_str().unwrap().to_owned();
    assert_eq!(put_chair["byteLen"], chair_glb.len());

    let (code, put_door, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "asset",
        "put",
        door_glb_path.to_str().unwrap(),
        "--format",
        "glb",
    ]);
    assert_eq!(code, 0);
    let door_sha = put_door["sha256"].as_str().unwrap().to_owned();

    let (code, put_unused, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "asset",
        "put",
        unused_glb_path.to_str().unwrap(),
        "--format",
        "glb",
    ]);
    assert_eq!(code, 0);
    let unused_sha = put_unused["sha256"].as_str().unwrap().to_owned();

    // 2. Create document with FamilyType (MeshRef + ConnectorDef), OpeningType(familyTypeId),
    //    WallFace Primitives FamilyType, and FamilyInstance placements
    let (code, _, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--id",
        "fam-doc",
        "--name",
        "Families E2E",
    ]);
    assert_eq!(code, 0);

    let intent_file = write_json_file(
        tmp.path(),
        "fam-intent.json",
        &json!({
            "type": "batch",
            "items": [
                {
                    "as": "$mat",
                    "intent": {
                        "type": "createMaterial",
                        "name": "Concrete",
                        "category": "concrete",
                        "color": "#BFBFBF",
                        "opacity": 1.0
                    }
                },
                {
                    "as": "$wt",
                    "intent": {
                        "type": "createAssemblyType",
                        "name": "W200",
                        "usage": "wall",
                        "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }]
                    }
                },
                {
                    "as": "$ft_chair",
                    "intent": {
                        "type": "createFamilyType",
                        "name": "Chair GLB",
                        "category": "furniture",
                        "hosting": "free",
                        "shape": {
                            "kind": "meshRef",
                            "sha256": chair_sha,
                            "format": "glb",
                            "bboxMin": [-0.3, -0.3, 0.0],
                            "bboxMax": [0.3, 0.3, 0.9]
                        },
                        "connectors": [
                            {
                                "id": "pwr",
                                "position": [0.0, 0.0, 0.1],
                                "direction": [0.0, 0.0, 1.0],
                                "domain": "power",
                                "flow": "in",
                                "profile": { "kind": "circle", "radius": 0.02 }
                            }
                        ]
                    }
                },
                {
                    "as": "$ft_door",
                    "intent": {
                        "type": "createFamilyType",
                        "name": "Door Leaf GLB",
                        "category": "doorAssembly",
                        "hosting": "opening",
                        "shape": {
                            "kind": "meshRef",
                            "sha256": door_sha,
                            "format": "glb",
                            "bboxMin": [-0.45, -0.05, 0.0],
                            "bboxMax": [0.45, 0.05, 2.1]
                        }
                    }
                },
                {
                    "as": "$ft_stat",
                    "intent": {
                        "type": "createFamilyType",
                        "name": "Wall Thermostat",
                        "category": "sensor",
                        "hosting": "wallFace",
                        "shape": {
                            "kind": "primitives",
                            "items": [
                                {
                                    "kind": "box",
                                    "min": [-0.06, 0.0, -0.06],
                                    "max": [0.06, 0.03, 0.06],
                                    "materialId": "$mat"
                                }
                            ]
                        }
                    }
                },
                {
                    "as": "$ot_door",
                    "intent": {
                        "type": "createOpeningType",
                        "name": "D900",
                        "kind": "door",
                        "defaultWidth": 0.9,
                        "defaultHeight": 2.1,
                        "defaultSill": 0.0,
                        "operation": "singleSwing",
                        "familyTypeId": "$ft_door"
                    }
                },
                { "as": "$b", "intent": { "type": "createBuilding", "name": "B1" } },
                {
                    "as": "$st",
                    "intent": {
                        "type": "createStorey",
                        "buildingId": "$b",
                        "name": "L1",
                        "elevation": 0.0,
                        "height": 3.0
                    }
                },
                {
                    "as": "$wall",
                    "intent": {
                        "type": "createWall",
                        "storeyId": "$st",
                        "typeId": "$wt",
                        "name": "Wall 1",
                        "start": [0.0, 0.0],
                        "end": [6.0, 0.0]
                    }
                },
                {
                    "as": "$door",
                    "intent": {
                        "type": "createOpening",
                        "hostId": "$wall",
                        "name": "Entry Door",
                        "kind": "door",
                        "typeId": "$ot_door",
                        "offsetAlongAxis": 1.0,
                        "sillHeight": 0.0,
                        "width": 0.9,
                        "height": 2.1,
                        "flipFacing": true
                    }
                },
                {
                    "as": "$chair",
                    "intent": {
                        "type": "placeFamilyInstance",
                        "storeyId": "$st",
                        "typeId": "$ft_chair",
                        "name": "Desk Chair",
                        "placement": {
                            "mode": "free",
                            "placement": { "position": [3.0, 2.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] }
                        },
                        "meta": { "mark": "CH-1" }
                    }
                },
                {
                    "as": "$stat",
                    "intent": {
                        "type": "placeOnWallFace",
                        "storeyId": "$st",
                        "typeId": "$ft_stat",
                        "wallId": "$wall",
                        "name": "T-Stat",
                        "offsetAlongCurve": 4.0,
                        "elevationFromBase": 1.5,
                        "side": "left",
                        "meta": { "mark": "TS-1" }
                    }
                }
            ]
        }),
    );

    let (code, commit_val, stderr) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "fam-doc",
        "--base-rev",
        "0",
        "--file",
        intent_file.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let storey_id = commit_val["compiled"]["refMap"]["$st"]
        .as_str()
        .unwrap()
        .to_owned();

    // 3. Query FamilyType & FamilyInstance
    let (code, q_fam, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "fam-doc",
        "--types",
        "FamilyType,FamilyInstance",
        "--compact",
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_fam["total"], 5);

    // 4. `render-plan` emits instances for Chair AND Door Opening
    let rp_out = run_bimbo(&["--db", db_str, "render-plan", "fam-doc"]);
    assert_eq!(rp_out.status.code(), Some(0));
    let plan: RenderPlan = serde_json::from_slice(&rp_out.stdout).unwrap();
    assert_eq!(plan.instances.len(), 2);
    assert!(plan.instances.iter().any(|i| i.sha256 == chair_sha));
    assert!(plan.instances.iter().any(|i| i.sha256 == door_sha));

    // 5. `svg` renders family-instances
    let svg_out = run_bimbo(&["--db", db_str, "svg", "fam-doc", &storey_id]);
    assert_eq!(svg_out.status.code(), Some(0));
    let svg = String::from_utf8(svg_out.stdout).unwrap();
    assert!(svg.contains(r#"id="family-instances""#));
    assert!(svg.contains("CH-1"));
    assert!(svg.contains("TS-1"));

    // 6. Verify Engine find_missing_assets_for_doc == [] and GC removes unused asset
    let (code, gc_res, _) = run_bimbo_json(&["--db", db_str, "asset", "gc"]);
    assert_eq!(code, 0);
    assert_eq!(gc_res["deletedCount"], 1);

    let out_chair_glb = tmp.path().join("chair-out.glb");
    let get_chair_out = run_bimbo(&[
        "--db",
        db_str,
        "asset",
        "get",
        &chair_sha,
        out_chair_glb.to_str().unwrap(),
    ]);
    assert_eq!(get_chair_out.status.code(), Some(0));
    assert_eq!(std::fs::read(&out_chair_glb).unwrap(), chair_glb);

    let missing_out = run_bimbo(&[
        "--db",
        db_str,
        "asset",
        "get",
        &unused_sha,
        tmp.path().join("unused-out.glb").to_str().unwrap(),
    ]);
    assert_ne!(missing_out.status.code(), Some(0));

    let engine = BimEngine::open_sqlite(&db_path).unwrap();
    assert!(engine
        .find_missing_assets_for_doc("fam-doc")
        .unwrap()
        .is_empty());
}

#[test]
fn cli_mep_multi_storey_clash_trace_render_and_svg_e2e() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("mep-e2e.db");
    let db_str = db_path.to_str().unwrap();

    let (code, _, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--id",
        "mep-house",
        "--name",
        "MEP Multi-Storey House",
    ]);
    assert_eq!(code, 0);

    // Step 1: Structure + Equipment + Profiles + Cold Water / Sewage / Power systems
    let setup_file = write_json_file(
        tmp.path(),
        "mep-setup.json",
        &json!({
            "type": "batch",
            "items": [
                { "as": "$mat_steel", "intent": { "type": "createMaterial", "name": "Steel", "category": "steel", "color": "#808080", "opacity": 1.0 } },
                { "as": "$bldg", "intent": { "type": "createBuilding", "name": "House", "kind": "residential" } },
                { "as": "$s1", "intent": { "type": "createStorey", "buildingId": "$bldg", "name": "Ground", "elevation": 0.0, "height": 3.0, "kind": "ground" } },
                { "as": "$s2", "intent": { "type": "createStorey", "buildingId": "$bldg", "name": "Upper", "elevation": 3.0, "height": 3.0, "kind": "typical" } },
                { "as": "$p_beam", "intent": { "type": "createProfileType", "name": "Beam 300", "usage": "structural", "profile": { "kind": "rect", "width": 0.3, "height": 0.3 }, "materialId": "$mat_steel" } },
                { "as": "$p_pipe", "intent": { "type": "createProfileType", "name": "DN50", "usage": "pipe", "profile": { "kind": "circle", "radius": 0.05 }, "materialId": "$mat_steel" } },
                { "as": "$p_cond", "intent": { "type": "createProfileType", "name": "Conduit 32", "usage": "conduit", "profile": { "kind": "circle", "radius": 0.016 }, "materialId": "$mat_steel" } },
                { "as": "$beam", "intent": { "type": "createMember", "storeyId": "$s1", "typeId": "$p_beam", "name": "Clash Beam", "role": "beam", "curve": { "kind": "line", "start": [0.0, 3.0, 2.2], "end": [6.0, 3.0, 2.2] } } },
                {
                    "as": "$ft_pump",
                    "intent": {
                        "type": "createFamilyType",
                        "name": "Pump",
                        "category": "plumbingEquipment",
                        "hosting": "free",
                        "shape": { "kind": "primitives", "items": [{ "kind": "box", "min": [-0.2, -0.2, 0.0], "max": [0.2, 0.2, 0.4], "materialId": "$mat_steel" }] },
                        "connectors": [{ "id": "out", "position": [0.2, 0.0, 0.25], "direction": [1.0, 0.0, 0.0], "domain": "coldWater", "flow": "out", "profile": { "kind": "circle", "radius": 0.05 } }]
                    }
                },
                {
                    "as": "$ft_sink",
                    "intent": {
                        "type": "createFamilyType",
                        "name": "Sink",
                        "category": "sanitary",
                        "hosting": "free",
                        "shape": { "kind": "primitives", "items": [{ "kind": "box", "min": [-0.2, -0.2, 0.0], "max": [0.2, 0.2, 0.8], "materialId": "$mat_steel" }] },
                        "connectors": [{ "id": "cw_in", "position": [-0.2, 0.0, 0.5], "direction": [-1.0, 0.0, 0.0], "domain": "coldWater", "flow": "in", "profile": { "kind": "circle", "radius": 0.05 } }]
                    }
                },
                {
                    "as": "$ft_valve",
                    "intent": {
                        "type": "createFamilyType",
                        "name": "Gate Valve",
                        "category": "valve",
                        "hosting": "inline",
                        "shape": { "kind": "primitives", "items": [{ "kind": "box", "min": [-0.08, -0.08, -0.08], "max": [0.08, 0.08, 0.08], "materialId": "$mat_steel" }] }
                    }
                },
                { "as": "$pump", "intent": { "type": "placeFamilyInstance", "storeyId": "$s1", "typeId": "$ft_pump", "name": "Pump 1", "placement": { "mode": "free", "placement": { "position": [1.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] } } } },
                { "as": "$sink", "intent": { "type": "placeFamilyInstance", "storeyId": "$s1", "typeId": "$ft_sink", "name": "Sink 1", "placement": { "mode": "free", "placement": { "position": [5.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] } }, "meta": { "mark": "SK-1" } } },
                { "as": "$sys_cw", "intent": { "type": "createMepSystem", "parentId": "$bldg", "name": "Cold Water", "domain": "coldWater", "color": "#1E88E5", "sourceInstanceId": "$pump" } },
                {
                    "as": "$cw_conn",
                    "intent": {
                        "type": "connectEquipment",
                        "systemId": "$sys_cw",
                        "from": { "instanceId": "$pump", "connectorId": "out" },
                        "to": { "instanceId": "$sink", "connectorId": "cw_in" },
                        "waypoints": [[3.0, 1.0, 0.25]],
                        "kind": "pipe",
                        "typeId": "$p_pipe",
                        "insulationThickness": 0.02
                    }
                },
                {
                    "as": "$valve",
                    "intent": {
                        "type": "placeInlineOnSegment",
                        "segmentId": "$cw_conn",
                        "paramT": 0.5,
                        "typeId": "$ft_valve",
                        "name": "Shutoff Valve",
                        "meta": { "mark": "V-1" }
                    }
                },
                {
                    "intent": {
                        "type": "branchFromSegment",
                        "segmentId": "$cw_conn",
                        "splitAtT": 0.4,
                        "branchTypeId": "$p_pipe",
                        "branchPoints": [[3.0, 3.0, 0.25], [3.0, 3.0, 3.2]]
                    }
                },
                {
                    "as": "$sys_sew",
                    "intent": {
                        "type": "createMepSystem",
                        "parentId": "$bldg",
                        "name": "Sewage",
                        "domain": "sewage",
                        "color": "#795548",
                        "specs": { "kind": "fluid", "medium": "wastewater", "minSlope": 0.02 }
                    }
                },
                {
                    "intent": {
                        "type": "routeMepPolyline",
                        "systemId": "$sys_sew",
                        "kind": "pipe",
                        "typeId": "$p_pipe",
                        "points": [[5.0, 2.0, 0.5], [1.0, 2.0, 0.4]],
                        "storeyId": "$s1"
                    }
                },
                {
                    "as": "$sys_pwr",
                    "intent": {
                        "type": "createMepSystem",
                        "parentId": "$bldg",
                        "name": "Power",
                        "domain": "power",
                        "color": "#E53935",
                        "specs": { "kind": "electrical", "voltageV": 230.0, "phases": 1, "breakerAmps": 16.0 }
                    }
                },
                {
                    "intent": {
                        "type": "routeMepPolyline",
                        "systemId": "$sys_pwr",
                        "kind": "conduit",
                        "typeId": "$p_cond",
                        "points": [[0.5, 4.0, 2.6], [4.5, 4.0, 2.6]],
                        "storeyId": "$s1"
                    }
                }
            ]
        }),
    );

    let (code, c_res, stderr) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "mep-house",
        "--base-rev",
        "0",
        "--file",
        setup_file.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let sys_cw = c_res["compiled"]["refMap"]["$sys_cw"]
        .as_str()
        .unwrap()
        .to_owned();
    let s1_id = c_res["compiled"]["refMap"]["$s1"]
        .as_str()
        .unwrap()
        .to_owned();
    let beam_id = c_res["compiled"]["refMap"]["$beam"]
        .as_str()
        .unwrap()
        .to_owned();

    // Query coldWater MepSegments
    let (code, q_cw, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "mep-house",
        "--system-id",
        &sys_cw,
        "--domain",
        "coldWater",
        "--types",
        "MepSegment",
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_cw["total"], 5);

    // Trace Cold Water system
    let (code, trace, _) = run_bimbo_json(&["--db", db_str, "trace-system", "mep-house", &sys_cw]);
    assert_eq!(code, 0);
    assert_eq!(trace["isConnected"], true);
    assert_eq!(trace["segmentCount"], 5);
    assert!(trace["totalLengthM"].as_f64().unwrap() > 8.0);

    // Clashes detects the intentional vertical riser [3, 3, 0.25..3.2] crossing Clash Beam at z=2.2!
    let (code, clashes_res, _) =
        run_bimbo_json(&["--db", db_str, "clashes", "mep-house", "--clearance", "0.0"]);
    assert_eq!(code, 0);
    let clashes = clashes_res["clashes"].as_array().unwrap();
    assert_eq!(clashes.len(), 1, "expected 1 beam clash, got: {clashes:?}");
    assert_eq!(clashes[0]["kind"], "mepStructural");
    assert_eq!(clashes[0]["entityB"], beam_id);

    // RenderPlan includes MEP segment sweeps + insulation shell + node spheres + inline valve
    let rp_out = run_bimbo(&["--db", db_str, "render-plan", "mep-house"]);
    assert_eq!(rp_out.status.code(), Some(0));
    let plan: RenderPlan = serde_json::from_slice(&rp_out.stdout).unwrap();
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::MepSegment));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::MepNode));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.opacity < 0.5 && m.entity_type == EntityType::MepSegment));

    // SVG floorplan includes colored <g id="mep"> layer & inline valve mark
    let svg_out = run_bimbo(&["--db", db_str, "svg", "mep-house", &s1_id]);
    assert_eq!(svg_out.status.code(), Some(0));
    let svg = String::from_utf8(svg_out.stdout).unwrap();
    assert!(svg.contains(r#"id="mep""#));
    assert!(svg.contains(r##"stroke="#1E88E5""##));
    assert!(svg.contains(r##"stroke="#795548""##));
    assert!(svg.contains(r##"stroke="#E53935""##));
    assert!(svg.contains("V-1"));
}

#[test]
fn cli_full_38_entity_masterplan_to_rebar_e2e() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("masterplan-38.db");
    let db_str = db_path.to_str().unwrap();

    let (code, _, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "init",
        "--id",
        "masterplan",
        "--name",
        "Full 38-Entity Masterplan",
    ]);
    assert_eq!(code, 0);

    let intent_file = write_json_file(
        tmp.path(),
        "masterplan-intent.json",
        &json!({
            "type": "batch",
            "items": [
                { "as": "$mat_conc", "intent": { "type": "createMaterial", "name": "Concrete", "category": "concrete", "color": "#BFBFBF", "opacity": 1.0, "densityKgM3": 2400.0 } },
                { "as": "$mat_steel", "intent": { "type": "createMaterial", "name": "Rebar Steel", "category": "steel", "color": "#607D8B", "opacity": 1.0, "densityKgM3": 7850.0 } },
                { "as": "$asm_wall", "intent": { "type": "createAssemblyType", "name": "W200", "usage": "wall", "layers": [{ "materialId": "$mat_conc", "thickness": 0.2, "role": "structure" }] } },
                { "as": "$asm_slab", "intent": { "type": "createAssemblyType", "name": "S250", "usage": "slab", "layers": [{ "materialId": "$mat_conc", "thickness": 0.25, "role": "structure" }] } },
                { "as": "$asm_cov", "intent": { "type": "createAssemblyType", "name": "Tile", "usage": "covering", "layers": [{ "materialId": "$mat_conc", "thickness": 0.03, "role": "finish" }] } },
                { "as": "$ph1", "intent": { "type": "createPhase", "name": "Phase 1 Existing", "order": 1, "kind": "existing" } },
                { "as": "$ph2", "intent": { "type": "createPhase", "name": "Phase 2 Expansion", "order": 2, "kind": "newConstruction" } },
                {
                    "as": "$terr",
                    "intent": {
                        "type": "createTerrain",
                        "name": "Site Terrain",
                        "surface": {
                            "boundary": { "kind": "polygon", "outer": [[-10.0, -10.0], [30.0, -10.0], [30.0, 30.0], [-10.0, 30.0]], "holes": [] },
                            "points": [[0.0, 0.0, 0.0], [20.0, 20.0, 1.2]],
                            "breaklines": []
                        },
                        "baseThickness": 2.0
                    }
                },
                {
                    "intent": {
                        "type": "excavateTerrain",
                        "terrainId": "$terr",
                        "geometry": { "kind": "polygon", "outer": [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]], "holes": [] },
                        "bottomElevation": -1.5
                    }
                },
                {
                    "as": "$road",
                    "intent": {
                        "type": "createSiteElement",
                        "name": "Access Road",
                        "kind": "road",
                        "geometry": { "shape": "corridor", "path": [{ "kind": "line", "start": [-8.0, -6.0], "end": [24.0, -6.0] }], "width": 4.0 },
                        "elevationOffset": 0.1,
                        "drapeOnTerrain": true
                    }
                },
                { "as": "$bldg", "intent": { "type": "createBuilding", "name": "Main Building", "kind": "mixed" } },
                { "as": "$s1", "intent": { "type": "createStorey", "buildingId": "$bldg", "name": "Ground", "elevation": 0.0, "height": 3.5, "kind": "ground" } },
                { "as": "$s2", "intent": { "type": "createStorey", "buildingId": "$bldg", "name": "Second", "elevation": 3.5, "height": 3.5, "kind": "typical" } },
                {
                    "as": "$mass",
                    "intent": {
                        "type": "createMass",
                        "parentId": "$bldg",
                        "name": "Tower Mass",
                        "operation": "solid",
                        "usage": "commercial",
                        "form": {
                            "mode": "lofted",
                            "base": { "outer": [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]], "holes": [] },
                            "top": { "outer": [[1.0, 1.0], [9.0, 1.0], [9.0, 7.0], [1.0, 7.0]], "holes": [] },
                            "baseOffset": 0.0,
                            "height": 7.0
                        },
                        "meta": { "phase": { "createdPhaseId": "$ph2" } }
                    }
                },
                {
                    "as": "$slab1",
                    "intent": {
                        "type": "createSlab",
                        "storeyId": "$s1",
                        "typeId": "$asm_slab",
                        "name": "Ground Slab",
                        "kind": "floor",
                        "geometry": { "kind": "polygon", "outer": [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]], "holes": [] },
                        "elevationOffset": 0.0
                    }
                },
                {
                    "as": "$cov1",
                    "intent": {
                        "type": "createCovering",
                        "storeyId": "$s1",
                        "typeId": "$asm_cov",
                        "name": "Floor Tiles",
                        "kind": "flooring",
                        "hostId": "$slab1",
                        "surface": {
                            "mode": "horizontal",
                            "geometry": { "kind": "polygon", "outer": [[0.5, 0.5], [9.5, 0.5], [9.5, 7.5], [0.5, 7.5]], "holes": [] },
                            "elevationOffset": 0.0,
                            "extrudeUp": true
                        }
                    }
                },
                {
                    "as": "$rebar1",
                    "intent": {
                        "type": "createReinforcement",
                        "hostId": "$slab1",
                        "name": "Bottom BarSet",
                        "materialId": "$mat_steel",
                        "diameter": 0.016,
                        "grade": "B500B",
                        "spec": {
                            "kind": "barSet",
                            "path": [{ "kind": "line", "start": [0.5, 0.5, -0.15], "end": [9.5, 0.5, -0.15] }],
                            "bendRadius": 0.04,
                            "distribution": { "direction": [0.0, 1.0, 0.0], "spacing": 0.25, "count": 10 }
                        }
                    }
                },
                {
                    "as": "$w_tpl",
                    "intent": {
                        "type": "createWall",
                        "storeyId": "$s1",
                        "typeId": "$asm_wall",
                        "name": "Unit Wall",
                        "start": [0.0, 0.0],
                        "end": [6.0, 0.0],
                        "height": 3.5
                    }
                },
                {
                    "as": "$grp1",
                    "intent": {
                        "type": "createGroup",
                        "parentId": "$s1",
                        "name": "Typical Unit",
                        "kind": "typicalApartment",
                        "memberIds": ["$w_tpl"],
                        "templateKey": "unit-1"
                    }
                },
                {
                    "as": "$grp2",
                    "intent": {
                        "type": "syncGroupFromTemplate",
                        "sourceGroupId": "$grp1",
                        "targetParentId": "$s2",
                        "offset": [0.0, 0.0, 0.0],
                        "targetName": "Typical Unit L2"
                    }
                },
                {
                    "as": "$link_mep",
                    "intent": {
                        "type": "createModelLink",
                        "parentId": "$bldg",
                        "name": "External MEP Model",
                        "uri": "file:///federation/mep.bimbo.json",
                        "discipline": "mep",
                        "placement": { "position": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0] },
                        "readOnly": true,
                        "pinnedRevision": 3
                    }
                }
            ]
        }),
    );

    let (code, c_res, stderr) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "masterplan",
        "--base-rev",
        "0",
        "--file",
        intent_file.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let ph1_id = c_res["compiled"]["refMap"]["$ph1"]
        .as_str()
        .unwrap()
        .to_owned();
    let ph2_id = c_res["compiled"]["refMap"]["$ph2"]
        .as_str()
        .unwrap()
        .to_owned();
    let s1_id = c_res["compiled"]["refMap"]["$s1"]
        .as_str()
        .unwrap()
        .to_owned();

    // Query Group, ModelLink, Mass filtered by phase
    let (code, q_links, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "masterplan",
        "--types",
        "ModelLink,Group",
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_links["total"], 3); // $grp1, $grp2, $link_mep

    let (code, q_mass_p1, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "query",
        "masterplan",
        "--types",
        "Mass",
        "--as-of-phase",
        &ph1_id,
    ]);
    assert_eq!(code, 0);
    assert_eq!(q_mass_p1["total"], 0);

    for (phase, has_tower) in [(&ph1_id, false), (&ph2_id, true)] {
        let path = tmp.path().join("issue.ifc");
        let output = run_bimbo(&[
            "--db",
            db_str,
            "export-ifc",
            "masterplan",
            path.to_str().unwrap(),
            "--phase",
            phase,
        ]);
        assert!(output.status.success());
        assert_eq!(
            std::fs::read_to_string(path)
                .unwrap()
                .contains("Tower Mass"),
            has_tower
        );
    }

    // Quantities at Phase 2: GFA = 80 m2, lofted mass volume > 300 m3, rebar mass > 100 kg
    let (code, qty, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "quantities",
        "masterplan",
        "--phase",
        &ph2_id,
    ]);
    assert_eq!(code, 0);
    assert!((qty["totalGrossFloorAreaM2"].as_f64().unwrap() - 80.0).abs() < 1e-6);
    assert!(qty["massVolumeByUsage"]["commercial"].as_f64().unwrap() > 300.0);
    assert!(qty["rebarMassKg"].as_f64().unwrap() > 100.0);

    // RenderPlan with --include-rebar and --phase
    let rp_out = run_bimbo(&[
        "--db",
        db_str,
        "render-plan",
        "masterplan",
        "--phase",
        &ph2_id,
        "--include-rebar",
    ]);
    assert_eq!(rp_out.status.code(), Some(0));
    let plan: RenderPlan = serde_json::from_slice(&rp_out.stdout).unwrap();
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Terrain));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::SiteElement));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Mass));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Covering));
    assert!(plan
        .meshes
        .iter()
        .any(|m| m.entity_type == EntityType::Reinforcement));

    // SVG on Ground storey includes site terrain/road + coverings
    let svg_out = run_bimbo(&["--db", db_str, "svg", "masterplan", &s1_id]);
    assert_eq!(svg_out.status.code(), Some(0));
    let svg = String::from_utf8(svg_out.stdout).unwrap();
    assert!(svg.contains(r#"id="site""#));
    assert!(svg.contains(r#"id="coverings""#));
}

#[tokio::test]
async fn cli_schema_dump_and_glb_ifc_export_cli_and_http_e2e() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("interop.db");
    let db_str = db_path.to_str().unwrap();

    // 1. bimbo schema <out_dir>
    let schema_dir = tmp.path().join("schemas");
    let (code, schema_res, _) = run_bimbo_json(&["schema", schema_dir.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert_eq!(schema_res["files"].as_array().unwrap().len(), 4);
    for fname in [
        "model.schema.json",
        "entity.schema.json",
        "patch.schema.json",
        "intent.schema.json",
    ] {
        let content = std::fs::read_to_string(schema_dir.join(fname)).unwrap();
        let parsed: Value = serde_json::from_str(&content).unwrap();
        assert!(parsed.is_object());
    }

    // 2. Seed two-storey house
    let (code, _, _) =
        run_bimbo_json(&["--db", db_str, "init", "--id", "house", "--name", "House"]);
    assert_eq!(code, 0);
    let (code, commit_res, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "commit",
        "house",
        "--base-rev",
        "0",
        "--file",
        fixture_path().to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(commit_res["commit"]["status"], "committed");

    // 3. bimbo export-glb
    let glb_path = tmp.path().join("out/house.glb");
    let (code, glb_res, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "export-glb",
        "house",
        glb_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert!(glb_res["bytes"].as_u64().unwrap() > 100);
    let glb_bytes = std::fs::read(&glb_path).unwrap();
    assert_eq!(&glb_bytes[0..4], b"glTF");
    assert_eq!(u32::from_le_bytes(glb_bytes[4..8].try_into().unwrap()), 2);

    // 4. bimbo export-ifc
    let ifc_path = tmp.path().join("out/house.ifc");
    let (code, ifc_res, _) = run_bimbo_json(&[
        "--db",
        db_str,
        "export-ifc",
        "house",
        ifc_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    assert!(ifc_res["bytes"].as_u64().unwrap() > 100);
    let ifc_text = std::fs::read_to_string(&ifc_path).unwrap();
    assert!(ifc_text.contains("IFC4X3_ADD2"));
    assert!(ifc_text.contains("IFCWALL("));
    assert!(ifc_text.contains("IFCPOLYGONALFACESET("));

    // 5. HTTP /export.glb & /export.ifc
    let engine = Arc::new(BimEngine::open_sqlite(&db_path).unwrap());
    let addr = pick_free_addr();
    let base_url = format!("http://{addr}");
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_handle = tokio::spawn(async move {
        bimbo_server::serve_with_shutdown(engine, addr, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });

    let base_url_clone = base_url.clone();
    tokio::task::spawn_blocking(move || {
        wait_for_health(&base_url_clone, Duration::from_secs(5));
        let glb_resp = ureq::get(&format!("{base_url_clone}/api/v1/docs/house/export.glb"))
            .call()
            .unwrap();
        assert_eq!(glb_resp.status(), 200);
        assert_eq!(glb_resp.content_type(), "model/gltf-binary");
        let mut http_glb = Vec::new();
        std::io::Read::read_to_end(&mut glb_resp.into_reader(), &mut http_glb).unwrap();
        assert_eq!(&http_glb[0..4], b"glTF");

        let ifc_resp = ureq::get(&format!("{base_url_clone}/api/v1/docs/house/export.ifc"))
            .call()
            .unwrap();
        assert_eq!(ifc_resp.status(), 200);
        assert!(ifc_resp.content_type().starts_with("application/x-step"));
        let http_ifc = ifc_resp.into_string().unwrap();
        assert!(http_ifc.contains("IFC4X3_ADD2"));
        assert!(http_ifc.contains("IFCWALL("));
        assert!(http_ifc.contains("IFCPOLYGONALFACESET("));
        let error = ureq::get(&format!(
            "{base_url_clone}/api/v1/docs/house/export.ifc?phaseId=missing"
        ))
        .call()
        .unwrap_err();
        assert!(matches!(error, ureq::Error::Status(422, _)));
    })
    .await
    .unwrap();

    let _ = shutdown_tx.send(());
    let _ = server_handle.await;
}
