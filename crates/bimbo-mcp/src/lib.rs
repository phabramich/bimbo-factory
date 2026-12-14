//! Layer 4: stdio JSON-RPC 2.0 MCP server (local SQLite and remote HTTP backend).

pub mod backend;
pub mod tools;

use std::io::{self, BufRead, Write};

use serde::Deserialize;
use serde_json::{json, Value};
use thiserror::Error;
use tracing::{debug, warn};

pub use backend::{
    BackendError, CheckModelResponse, CommitIntentResponse, CommitIntentSummary, HttpBackend,
    LocalBackend, McpBackend, SchemaTarget,
};
pub use tools::{call_tool, tool_definitions, ToolCallOutcome, ToolDefinition, DEFAULT_ACTOR};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "bimbo";
pub const SERVER_VERSION: &str = "0.1.0";

const ERR_PARSE_ERROR: i64 = -32700;
const ERR_INVALID_REQUEST: i64 = -32600;
const ERR_METHOD_NOT_FOUND: i64 = -32601;
const ERR_INVALID_PARAMS: i64 = -32602;

#[derive(Debug, Error)]
pub enum McpError {
    #[error("stdio I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ToolsCallParams {
    name: String,
    #[serde(default)]
    arguments: Value,
}

fn format_result(id: Value, result: Value) -> String {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    });
    serde_json::to_string(&payload).unwrap_or_else(|_| {
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32603,\"message\":\"internal serialization error\"}}".to_owned()
    })
}

fn format_error(id: Value, code: i64, message: &str) -> String {
    let payload = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    });
    serde_json::to_string(&payload).unwrap_or_else(|_| {
        "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32603,\"message\":\"internal serialization error\"}}".to_owned()
    })
}

/// Pure, testable JSON-RPC 2.0 message handler for a single NDJSON line.
///
/// Returns `Some(compact_json)` when a response must be written to `stdout`,
/// or `None` for notifications that expect no reply.
pub fn handle_message(backend: &dyn McpBackend, line: &str) -> Option<String> {
    let raw_val: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(err) => {
            warn!("MCP parse error: {err}");
            return Some(format_error(
                Value::Null,
                ERR_PARSE_ERROR,
                &format!("Parse error: {err}"),
            ));
        }
    };

    let req: JsonRpcRequest = match serde_json::from_value(raw_val.clone()) {
        Ok(r) => r,
        Err(err) => {
            let id = raw_val.get("id").cloned().unwrap_or(Value::Null);
            return Some(format_error(
                id,
                ERR_INVALID_REQUEST,
                &format!("Invalid Request: {err}"),
            ));
        }
    };

    debug!(method = %req.method, has_id = req.id.is_some(), "MCP request received");

    match req.method.as_str() {
        "notifications/initialized" | "notifications/cancelled" => None,
        "initialize" => {
            let id = req.id?;
            Some(format_result(
                id,
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    }
                }),
            ))
        }
        "ping" => {
            let id = req.id?;
            Some(format_result(id, json!({})))
        }
        "tools/list" => {
            let id = req.id?;
            Some(format_result(
                id,
                json!({
                    "tools": tool_definitions()
                }),
            ))
        }
        "tools/call" => {
            let id = req.id?;
            let params_val = match req.params {
                Some(v) => v,
                None => {
                    return Some(format_error(
                        id,
                        ERR_INVALID_PARAMS,
                        "Invalid params: missing params object",
                    ));
                }
            };
            let params: ToolsCallParams = match serde_json::from_value(params_val) {
                Ok(p) => p,
                Err(err) => {
                    return Some(format_error(
                        id,
                        ERR_INVALID_PARAMS,
                        &format!("Invalid params: {err}"),
                    ));
                }
            };

            let outcome = call_tool(backend, &params.name, params.arguments);
            Some(format_result(
                id,
                json!({
                    "content": [
                        {
                            "type": "text",
                            "text": outcome.text,
                        }
                    ],
                    "isError": outcome.is_error,
                }),
            ))
        }
        other => {
            // Per JSON-RPC 2.0, notifications (requests without an id) receive no response.
            let id = req.id?;
            Some(format_error(
                id,
                ERR_METHOD_NOT_FOUND,
                &format!("Method not found: {other}"),
            ))
        }
    }
}

/// Runs the MCP server over standard input/output using newline-delimited JSON-RPC 2.0.
///
/// `stdout` is strictly reserved for JSON-RPC messages; zero logs are ever written to `stdout`.
pub fn run_stdio(backend: Box<dyn McpBackend>) -> Result<(), McpError> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut line = String::new();

    loop {
        line.clear();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = handle_message(backend.as_ref(), trimmed) {
            writeln!(writer, "{response}")?;
            writer.flush()?;
        }
    }

    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use bimbo_engine::BimEngine;
    use bimbo_schema::{
        Entity, EntityMeta, MaterialCategory, MaterialEntity, PatchOp, PatchTransaction,
    };
    use serde_json::{json, Value};

    use super::*;

    fn rpc_call(backend: &dyn McpBackend, req: Value) -> Value {
        let line = serde_json::to_string(&req).unwrap();
        let resp = handle_message(backend, &line).expect("expected JSON-RPC response");
        assert!(!resp.contains('\n'), "NDJSON response must be single line");
        serde_json::from_str(&resp).unwrap()
    }

    fn tool_call(backend: &dyn McpBackend, id: i64, name: &str, arguments: Value) -> (Value, bool) {
        let resp = rpc_call(
            backend,
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": {
                    "name": name,
                    "arguments": arguments
                }
            }),
        );
        assert!(resp.get("error").is_none(), "unexpected RPC error: {resp}");
        let result = &resp["result"];
        let is_error = result["isError"].as_bool().unwrap();
        let text = result["content"][0]["text"].as_str().unwrap();
        let parsed = serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()));
        (parsed, is_error)
    }

    #[test]
    fn protocol_lifecycle_and_errors() {
        let backend = LocalBackend::new(Arc::new(BimEngine::in_memory()));

        // initialize
        let init = rpc_call(
            &backend,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1.0" }
                }
            }),
        );
        assert_eq!(init["id"], 1);
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(init["result"]["serverInfo"]["name"], "bimbo");
        assert_eq!(init["result"]["serverInfo"]["version"], "0.1.0");
        assert!(init["result"]["capabilities"]["tools"].is_object());

        // notifications/initialized & notifications/cancelled -> None
        assert!(handle_message(
            &backend,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());
        assert!(handle_message(
            &backend,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#
        )
        .is_none());

        // ping
        let ping = rpc_call(
            &backend,
            json!({ "jsonrpc": "2.0", "id": "p1", "method": "ping" }),
        );
        assert_eq!(ping["id"], "p1");
        assert_eq!(ping["result"], json!({}));

        // tools/list returns all tools with valid inputSchema
        let list = rpc_call(
            &backend,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        );
        let tools = list["result"]["tools"].as_array().unwrap();
        let expected_names = [
            "doc_list",
            "doc_create",
            "doc_summary",
            "query_entities",
            "inspect_entity",
            "schema_get",
            "plan_intent",
            "commit_intent",
            "commit_patch",
            "undo",
            "redo",
            "check_model",
            "list_missing_assets",
            "detect_clashes",
            "trace_mep_system",
            "compute_quantities",
            "check_norms",
            "coordination",
            "render_storey_svg",
        ];
        assert_eq!(tools.len(), expected_names.len());
        for expected in expected_names {
            let tool = tools
                .iter()
                .find(|t| t["name"] == expected)
                .unwrap_or_else(|| panic!("missing tool {expected}"));
            assert!(tool["description"].as_str().is_some());
            assert_eq!(tool["inputSchema"]["type"], "object");
            assert!(tool["inputSchema"]["properties"].is_object());
        }

        // Malformed JSON -> -32700 with id: null
        let bad_json = handle_message(&backend, "{not valid json").unwrap();
        let bad_val: Value = serde_json::from_str(&bad_json).unwrap();
        assert_eq!(bad_val["id"], Value::Null);
        assert_eq!(bad_val["error"]["code"], -32700);

        // Unknown method with id -> -32601
        let unknown = rpc_call(
            &backend,
            json!({ "jsonrpc": "2.0", "id": 99, "method": "no/suchMethod" }),
        );
        assert_eq!(unknown["id"], 99);
        assert_eq!(unknown["error"]["code"], -32601);

        // Unknown notification without id -> None
        assert!(
            handle_message(&backend, r#"{"jsonrpc":"2.0","method":"no/suchNotify"}"#).is_none()
        );
    }

    #[test]
    fn full_local_backend_flow_via_handle_message() {
        let backend = LocalBackend::new(Arc::new(BimEngine::in_memory()));

        // 1. doc_create
        let (created, is_err) = tool_call(
            &backend,
            1,
            "doc_create",
            json!({ "id": "house-1", "name": "Test House" }),
        );
        assert!(!is_err, "doc_create failed: {created}");
        assert_eq!(created["id"], "house-1");
        assert_eq!(created["revision"], 0);

        // 2. doc_list
        let (docs, is_err) = tool_call(&backend, 2, "doc_list", json!({}));
        assert!(!is_err);
        assert_eq!(docs.as_array().unwrap().len(), 1);

        // 3. schema_get (default intent + explicit model)
        let (intent_schema, is_err) = tool_call(&backend, 3, "schema_get", json!({}));
        assert!(!is_err);
        assert!(intent_schema.get("$schema").is_some());
        let (model_schema, is_err) =
            tool_call(&backend, 4, "schema_get", json!({ "target": "model" }));
        assert!(!is_err);
        assert!(model_schema.get("$schema").is_some());

        // Batch intent with $refs
        let batch_intent = json!({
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
                        "name": "C200",
                        "usage": "wall",
                        "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }]
                    }
                },
                {
                    "as": "$bldg",
                    "intent": {
                        "type": "createBuilding",
                        "name": "Main Building"
                    }
                },
                {
                    "as": "$storey",
                    "intent": {
                        "type": "createStorey",
                        "buildingId": "$bldg",
                        "name": "Level 1",
                        "elevation": 0.0,
                        "height": 3.0
                    }
                },
                {
                    "as": "$wall",
                    "intent": {
                        "type": "createWall",
                        "storeyId": "$storey",
                        "typeId": "$wt",
                        "name": "South Wall",
                        "start": [0.0, 0.0],
                        "end": [6.0, 0.0]
                    }
                },
                {
                    "as": "$open",
                    "intent": {
                        "type": "createOpening",
                        "wallId": "$wall",
                        "name": "Front Door",
                        "kind": "door",
                        "offsetAlongAxis": 1.5,
                        "sillHeight": 0.0,
                        "width": 1.0,
                        "height": 2.1
                    }
                }
            ]
        });

        // 4. plan_intent (dry-run only; must NOT bump revision)
        let (planned, is_err) = tool_call(
            &backend,
            5,
            "plan_intent",
            json!({ "docId": "house-1", "intent": batch_intent }),
        );
        assert!(!is_err, "plan_intent failed: {planned}");
        assert_eq!(planned["createdIds"].as_array().unwrap().len(), 6);

        let (summary_after_plan, is_err) =
            tool_call(&backend, 6, "doc_summary", json!({ "docId": "house-1" }));
        assert!(!is_err);
        assert_eq!(summary_after_plan["revision"], 0);

        // 5. commit_intent
        let (committed, is_err) = tool_call(
            &backend,
            7,
            "commit_intent",
            json!({
                "docId": "house-1",
                "baseRevision": 0,
                "intent": batch_intent
            }),
        );
        assert!(!is_err, "commit_intent failed: {committed}");
        assert_eq!(committed["commit"]["status"], "committed");
        assert_eq!(committed["commit"]["changeSet"]["revision"], 1);
        assert_eq!(committed["commit"]["changeSet"]["actor"], "mcp-agent");
        let storey_id = committed["compiled"]["refMap"]["$storey"]
            .as_str()
            .unwrap()
            .to_owned();
        let wall_id = committed["compiled"]["refMap"]["$wall"]
            .as_str()
            .unwrap()
            .to_owned();

        // 6. doc_summary
        let (summary, is_err) =
            tool_call(&backend, 8, "doc_summary", json!({ "docId": "house-1" }));
        assert!(!is_err);
        assert_eq!(summary["revision"], 1);
        assert_eq!(summary["countsByType"]["Wall"], 1);

        // 7. query_entities
        let (queried, is_err) = tool_call(
            &backend,
            9,
            "query_entities",
            json!({
                "docId": "house-1",
                "types": ["Wall"],
                "storeyId": storey_id,
                "compact": true
            }),
        );
        assert!(!is_err, "query_entities failed: {queried}");
        assert_eq!(queried["total"], 1);
        assert_eq!(queried["items"][0]["id"], wall_id);

        // 8. inspect_entity
        let (inspected, is_err) = tool_call(
            &backend,
            10,
            "inspect_entity",
            json!({
                "docId": "house-1",
                "entityId": wall_id,
                "includeParent": true,
                "includeChildren": true,
                "includeType": true
            }),
        );
        assert!(!is_err, "inspect_entity failed: {inspected}");
        assert_eq!(inspected["entity"]["id"], wall_id);
        assert_eq!(inspected["children"].as_array().unwrap().len(), 1);
        assert!(inspected["typeEntity"].is_object());

        // 9. check_model
        let (checked, is_err) =
            tool_call(&backend, 11, "check_model", json!({ "docId": "house-1" }));
        assert!(!is_err);
        assert_eq!(checked["revision"], 1);
        assert!(checked["diagnostics"].is_array());

        // 10. render_storey_svg (returns raw SVG string)
        let (svg_val, is_err) = tool_call(
            &backend,
            12,
            "render_storey_svg",
            json!({
                "docId": "house-1",
                "storeyId": storey_id,
                "widthPx": 800,
                "heightPx": 600
            }),
        );
        assert!(!is_err, "render_storey_svg failed: {svg_val}");
        let svg = svg_val.as_str().unwrap();
        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));

        // 11. commit_patch
        let mut entities = BTreeMap::new();
        entities.insert(
            "mat:brick".to_owned(),
            Arc::new(Entity::Material(MaterialEntity {
                id: "mat:brick".into(),
                name: "Brick".into(),
                parent: Some("site:main".into()),
                meta: EntityMeta::default(),
                category: MaterialCategory::Brick,
                color: "#B55239".into(),
                opacity: 1.0,
                density_kg_m3: Some(1800.0),
                thermal_conductivity_wmk: None,
                fire_class: None,
                strength_grade: None,
            })),
        );
        let tx = PatchTransaction {
            id: "patch-1".into(),
            base_revision: 1,
            ops: vec![PatchOp::ReplaceEntities { entities }],
        };
        let (patched, is_err) = tool_call(
            &backend,
            13,
            "commit_patch",
            json!({ "docId": "house-1", "transaction": tx }),
        );
        assert!(!is_err, "commit_patch failed: {patched}");
        assert_eq!(patched["status"], "committed");
        assert_eq!(patched["changeSet"]["revision"], 2);

        // 12. undo -> rev 3
        let (undone, is_err) = tool_call(
            &backend,
            14,
            "undo",
            json!({ "docId": "house-1", "baseRevision": 2 }),
        );
        assert!(!is_err, "undo failed: {undone}");
        assert_eq!(undone["changeSet"]["revision"], 3);
        assert_eq!(undone["changeSet"]["kind"], "undo");

        // 13. redo -> rev 4
        let (redone, is_err) = tool_call(
            &backend,
            15,
            "redo",
            json!({ "docId": "house-1", "baseRevision": 3 }),
        );
        assert!(!is_err, "redo failed: {redone}");
        assert_eq!(redone["changeSet"]["revision"], 4);
        assert_eq!(redone["changeSet"]["kind"], "redo");

        // Stale baseRevision -> isError: true with CONFLICT + currentRevision
        let (conflict, is_err) = tool_call(
            &backend,
            16,
            "commit_intent",
            json!({
                "docId": "house-1",
                "baseRevision": 0,
                "intent": { "type": "createBuilding", "name": "Stale" }
            }),
        );
        assert!(is_err);
        assert_eq!(conflict["code"], "CONFLICT");
        assert_eq!(conflict["currentRevision"], 4);

        // Invalid intent -> isError: true with structured errors
        let (invalid, is_err) = tool_call(
            &backend,
            17,
            "plan_intent",
            json!({
                "docId": "house-1",
                "intent": {
                    "type": "createMaterial",
                    "name": "Bad Color",
                    "category": "concrete",
                    "color": "not-a-hex",
                    "opacity": 1.0
                }
            }),
        );
        assert!(is_err);
        assert_eq!(invalid["code"], "VALIDATION_FAILED");
        assert!(!invalid["errors"].as_array().unwrap().is_empty());

        // Unknown doc -> isError: true with NOT_FOUND
        let (not_found, is_err) =
            tool_call(&backend, 18, "doc_summary", json!({ "docId": "missing" }));
        assert!(is_err);
        assert_eq!(not_found["code"], "NOT_FOUND");
    }

    #[test]
    fn v02_query_filters_and_tool_schema_include_new_entities() {
        let tools = tool_definitions();
        let query_tool = tools
            .iter()
            .find(|t| t.name == "query_entities")
            .expect("query_entities tool");
        let enum_vals = query_tool.input_schema["properties"]["types"]["items"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(enum_vals.len(), 38);
        assert!(enum_vals.iter().any(|v| v == "AssemblyType"));
        assert!(enum_vals.iter().any(|v| v == "CurtainWall"));
        assert!(enum_vals.iter().any(|v| v == "Footing"));
        assert!(enum_vals.iter().any(|v| v == "FamilyType"));
        assert!(enum_vals.iter().any(|v| v == "FamilyInstance"));
        assert!(enum_vals.iter().any(|v| v == "MepSystem"));
        assert!(enum_vals.iter().any(|v| v == "MepNode"));
        assert!(enum_vals.iter().any(|v| v == "MepSegment"));
        assert!(enum_vals.iter().any(|v| v == "Covering"));
        assert!(enum_vals.iter().any(|v| v == "Reinforcement"));
        assert!(enum_vals.iter().any(|v| v == "Group"));
        assert!(enum_vals.iter().any(|v| v == "Terrain"));
        assert!(enum_vals.iter().any(|v| v == "SiteElement"));
        assert!(enum_vals.iter().any(|v| v == "Mass"));
        assert!(enum_vals.iter().any(|v| v == "Phase"));
        assert!(enum_vals.iter().any(|v| v == "ModelLink"));
        assert!(query_tool.input_schema["properties"]["sectionId"].is_object());
        assert!(query_tool.input_schema["properties"]["zoneId"].is_object());
        assert!(query_tool.input_schema["properties"]["systemId"].is_object());
        assert!(query_tool.input_schema["properties"]["domain"].is_object());
        assert!(query_tool.input_schema["properties"]["asOfPhaseId"].is_object());
        assert!(query_tool.input_schema["properties"]["mark"].is_object());
        assert!(query_tool.input_schema["properties"]["structuralOnly"].is_object());

        let backend = LocalBackend::new(Arc::new(BimEngine::in_memory()));
        let (_, is_err) = tool_call(
            &backend,
            1,
            "doc_create",
            json!({ "id": "v02-mcp", "name": "v0.2 MCP Test" }),
        );
        assert!(!is_err);

        let (commit_res, is_err) = tool_call(
            &backend,
            2,
            "commit_intent",
            json!({
                "docId": "v02-mcp",
                "baseRevision": 0,
                "intent": {
                    "type": "batch",
                    "items": [
                        {
                            "as": "$mat",
                            "intent": {
                                "type": "createMaterial",
                                "name": "Steel",
                                "category": "steel",
                                "color": "#778899",
                                "opacity": 1.0
                            }
                        },
                        {
                            "as": "$prof",
                            "intent": {
                                "type": "createProfileType",
                                "name": "C300x300",
                                "usage": "structural",
                                "materialId": "$mat",
                                "profile": { "kind": "rect", "width": 0.3, "height": 0.3 }
                            }
                        },
                        {
                            "as": "$bldg",
                            "intent": { "type": "createBuilding", "name": "Tower" }
                        },
                        {
                            "as": "$sec",
                            "intent": { "type": "createSection", "buildingId": "$bldg", "name": "Section A" }
                        },
                        {
                            "as": "$s1",
                            "intent": { "type": "createStorey", "sectionId": "$sec", "name": "L1", "elevation": 0.0, "height": 3.0 }
                        },
                        {
                            "as": "$col",
                            "intent": {
                                "type": "createColumn",
                                "storeyId": "$s1",
                                "typeId": "$prof",
                                "name": "Col K1",
                                "base": [2.0, 2.0],
                                "structural": true,
                                "meta": { "mark": "K-1" }
                            }
                        },
                        {
                            "as": "$sp",
                            "intent": {
                                "type": "createSpace",
                                "storeyId": "$s1",
                                "name": "Hall",
                                "function": "corridor",
                                "geometry": {
                                    "kind": "polygon",
                                    "outer": [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]
                                }
                            }
                        },
                        {
                            "as": "$zone",
                            "intent": {
                                "type": "createZone",
                                "buildingId": "$bldg",
                                "name": "Core Zone",
                                "kind": "fireCompartment",
                                "spaceIds": ["$sp"]
                            }
                        }
                    ]
                }
            }),
        );
        assert!(!is_err, "commit_intent failed: {commit_res}");
        let sec_id = commit_res["compiled"]["refMap"]["$sec"]
            .as_str()
            .unwrap()
            .to_owned();
        let col_id = commit_res["compiled"]["refMap"]["$col"]
            .as_str()
            .unwrap()
            .to_owned();
        let sp_id = commit_res["compiled"]["refMap"]["$sp"]
            .as_str()
            .unwrap()
            .to_owned();
        let zone_id = commit_res["compiled"]["refMap"]["$zone"]
            .as_str()
            .unwrap()
            .to_owned();

        let (q_col, is_err) = tool_call(
            &backend,
            3,
            "query_entities",
            json!({
                "docId": "v02-mcp",
                "types": ["Column"],
                "sectionId": sec_id,
                "mark": "K-1",
                "structuralOnly": true,
                "compact": true
            }),
        );
        assert!(!is_err, "query_entities column failed: {q_col}");
        assert_eq!(q_col["total"], 1);
        assert_eq!(q_col["items"][0]["id"], col_id);

        let (q_zone, is_err) = tool_call(
            &backend,
            4,
            "query_entities",
            json!({
                "docId": "v02-mcp",
                "zoneId": zone_id,
                "compact": true
            }),
        );
        assert!(!is_err, "query_entities zone failed: {q_zone}");
        assert_eq!(q_zone["total"], 1);
        assert_eq!(q_zone["items"][0]["id"], sp_id);

        // FamilyType referencing missing asset -> list_missing_assets returns it
        let missing_sha = "f".repeat(64);
        let (_, is_err) = tool_call(
            &backend,
            5,
            "commit_intent",
            json!({
                "docId": "v02-mcp",
                "baseRevision": 1,
                "intent": {
                    "type": "createFamilyType",
                    "name": "Missing Fixture",
                    "category": "sanitary",
                    "shape": {
                        "kind": "meshRef",
                        "sha256": missing_sha,
                        "format": "glb",
                        "bboxMin": [-0.3, -0.3, 0.0],
                        "bboxMax": [0.3, 0.3, 0.8]
                    }
                }
            }),
        );
        assert!(!is_err);
        let (missing_res, is_err) = tool_call(
            &backend,
            6,
            "list_missing_assets",
            json!({ "docId": "v02-mcp" }),
        );
        assert!(!is_err, "list_missing_assets failed: {missing_res}");
        assert_eq!(missing_res["missingAssets"], json!([missing_sha]));
    }

    #[test]
    fn http_backend_preserves_409_and_422_json_error_bodies() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            for response_spec in [
                (
                    "409 Conflict",
                    r#"{"status":"conflict","currentRevision":7}"#,
                ),
                (
                    "422 Unprocessable Entity",
                    r#"{"status":"rejected","code":"VALIDATION_FAILED","message":"bad opening","errors":[{"code":"OPENING_OUT_OF_BOUNDS","entityId":"open:1","field":"offsetAlongAxis","message":"past wall end"}]}"#,
                ),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while let Ok(n) = stream.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    req_buf.extend_from_slice(&chunk[..n]);
                    if let Some(hdr_end) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&req_buf[..hdr_end]);
                        let content_len = headers
                            .lines()
                            .find_map(|line| {
                                let (k, v) = line.split_once(':')?;
                                k.trim()
                                    .eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        if req_buf.len() >= hdr_end + 4 + content_len {
                            break;
                        }
                    }
                }
                let (status_line, body) = response_spec;
                let http_resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(http_resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
        });

        let backend = HttpBackend::new(format!("http://{addr}"));

        // 1. 409 Conflict body preserved
        let (conflict, is_err) = tool_call(
            &backend,
            1,
            "undo",
            json!({ "docId": "doc-1", "baseRevision": 2 }),
        );
        assert!(is_err);
        assert_eq!(conflict["code"], "CONFLICT");
        assert_eq!(conflict["currentRevision"], 7);

        // 2. 422 Validation body preserved
        let (rejected, is_err) = tool_call(
            &backend,
            2,
            "plan_intent",
            json!({
                "docId": "doc-1",
                "intent": { "type": "createBuilding", "name": "B" }
            }),
        );
        assert!(is_err);
        assert_eq!(rejected["code"], "VALIDATION_FAILED");
        assert_eq!(rejected["message"], "bad opening");
        assert_eq!(rejected["errors"][0]["code"], "OPENING_OUT_OF_BOUNDS");

        server.join().unwrap();
    }

    #[test]
    fn v04_mep_tools_query_trace_and_detect_clashes() {
        let backend = LocalBackend::new(Arc::new(BimEngine::in_memory()));
        let (_, is_err) = tool_call(
            &backend,
            1,
            "doc_create",
            json!({ "id": "mep-mcp", "name": "MEP MCP" }),
        );
        assert!(!is_err);

        let (commit, is_err) = tool_call(
            &backend,
            2,
            "commit_intent",
            json!({
                "docId": "mep-mcp",
                "baseRevision": 0,
                "intent": {
                    "type": "batch",
                    "items": [
                        { "as": "$mat", "intent": { "type": "createMaterial", "name": "Steel", "category": "steel", "color": "#888888", "opacity": 1.0 } },
                        { "as": "$bldg", "intent": { "type": "createBuilding", "name": "B1", "kind": "residential" } },
                        { "as": "$s1", "intent": { "type": "createStorey", "buildingId": "$bldg", "name": "L1", "elevation": 0.0, "height": 3.0, "kind": "ground" } },
                        { "as": "$p_beam", "intent": { "type": "createProfileType", "name": "Beam", "usage": "structural", "profile": { "kind": "rect", "width": 0.3, "height": 0.3 }, "materialId": "$mat" } },
                        { "as": "$p_pipe", "intent": { "type": "createProfileType", "name": "Pipe", "usage": "pipe", "profile": { "kind": "circle", "radius": 0.05 }, "materialId": "$mat" } },
                        { "as": "$beam", "intent": { "type": "createMember", "storeyId": "$s1", "typeId": "$p_beam", "name": "Beam 1", "role": "beam", "curve": { "kind": "line", "start": [0.0, 2.0, 2.0], "end": [6.0, 2.0, 2.0] } } },
                        { "as": "$sys", "intent": { "type": "createMepSystem", "parentId": "$bldg", "name": "Cold Water", "domain": "coldWater", "color": "#1E88E5" } },
                        { "intent": { "type": "routeMepPolyline", "systemId": "$sys", "kind": "pipe", "typeId": "$p_pipe", "points": [[2.0, 2.0, 0.5], [2.0, 2.0, 2.8], [5.0, 2.0, 2.8]], "storeyId": "$s1" } }
                    ]
                }
            }),
        );
        assert!(!is_err, "commit failed: {commit}");
        let sys_id = commit["compiled"]["refMap"]["$sys"]
            .as_str()
            .unwrap()
            .to_owned();

        let (q_res, is_err) = tool_call(
            &backend,
            3,
            "query_entities",
            json!({
                "docId": "mep-mcp",
                "systemId": sys_id,
                "domain": "coldWater"
            }),
        );
        assert!(!is_err, "query failed: {q_res}");
        assert_eq!(q_res["total"], 5); // 3 nodes + 2 segments

        let (trace_res, is_err) = tool_call(
            &backend,
            4,
            "trace_mep_system",
            json!({ "docId": "mep-mcp", "systemId": sys_id }),
        );
        assert!(!is_err, "trace failed: {trace_res}");
        assert_eq!(trace_res["isConnected"], true);
        assert_eq!(trace_res["segmentCount"], 2);

        let (clash_res, is_err) = tool_call(
            &backend,
            5,
            "detect_clashes",
            json!({ "docId": "mep-mcp", "clearanceM": 0.0 }),
        );
        assert!(!is_err, "detect_clashes failed: {clash_res}");
        assert_eq!(clash_res["total"], 1);
        assert_eq!(clash_res["clashes"][0]["kind"], "mepStructural");

        let (report, is_err) =
            tool_call(&backend, 6, "coordination", json!({ "docId": "mep-mcp" }));
        assert!(!is_err, "coordination failed: {report}");
        assert_eq!(report["revision"], 1);
        assert_eq!(report["systems"][0]["id"], sys_id);
        assert_eq!(report["systems"][0]["lengthM"], trace_res["totalLengthM"]);
        assert_eq!(
            report["systems"][0]["openEndIds"].as_array().unwrap().len(),
            2
        );
    }

    #[test]
    fn v05_quantities_and_phase_query_mcp() {
        let backend = LocalBackend::new(Arc::new(BimEngine::in_memory()));
        let (_, is_err) = tool_call(
            &backend,
            1,
            "doc_create",
            json!({ "id": "v05-mcp", "name": "V05 MCP" }),
        );
        assert!(!is_err);

        let (c_res, is_err) = tool_call(
            &backend,
            2,
            "commit_intent",
            json!({
                "docId": "v05-mcp",
                "baseRevision": 0,
                "intent": {
                    "type": "batch",
                    "items": [
                        { "as": "$ph1", "intent": { "type": "createPhase", "name": "Existing", "order": 1, "kind": "existing" } },
                        { "as": "$ph2", "intent": { "type": "createPhase", "name": "New", "order": 2, "kind": "newConstruction" } },
                        {
                            "as": "$mass",
                            "intent": {
                                "type": "createMass",
                                "name": "Block",
                                "operation": "solid",
                                "usage": "commercial",
                                "form": {
                                    "mode": "extruded",
                                    "base": { "kind": "polygon", "outer": [[0.0, 0.0], [4.0, 0.0], [4.0, 5.0], [0.0, 5.0]], "holes": [] },
                                    "baseOffset": 0.0,
                                    "height": 3.0
                                },
                                "meta": { "phase": { "createdPhaseId": "$ph2" } }
                            }
                        }
                    ]
                }
            }),
        );
        assert!(!is_err, "commit failed: {c_res}");
        let ph1 = c_res["compiled"]["refMap"]["$ph1"]
            .as_str()
            .unwrap()
            .to_owned();
        let ph2 = c_res["compiled"]["refMap"]["$ph2"]
            .as_str()
            .unwrap()
            .to_owned();

        let (q1, is_err) = tool_call(
            &backend,
            3,
            "query_entities",
            json!({ "docId": "v05-mcp", "types": ["Mass"], "asOfPhaseId": ph1 }),
        );
        assert!(!is_err);
        assert_eq!(q1["total"], 0);

        let (qty2, is_err) = tool_call(
            &backend,
            4,
            "compute_quantities",
            json!({ "docId": "v05-mcp", "asOfPhaseId": ph2 }),
        );
        assert!(!is_err, "compute_quantities failed: {qty2}");
        assert!((qty2["massVolumeByUsage"]["commercial"].as_f64().unwrap() - 60.0).abs() < 1e-6);
    }
}
