use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use axum::body::{to_bytes, Body};
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use factory_server::{build_factory_router, FactoryServerConfig, FactoryState};
use serde::Deserialize;
use serde_json::{json, Value};
use tower::ServiceExt;

const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

enum McpBackend {
    Local {
        router: Router,
        rt: tokio::runtime::Runtime,
    },
    Remote {
        base_url: String,
    },
}

impl McpBackend {
    fn from_state(state: FactoryState) -> Result<Self, String> {
        let rt = tokio::runtime::Runtime::new()
            .map_err(|e| format!("failed to build tokio runtime: {e}"))?;
        let router = build_factory_router(state, FactoryServerConfig::default());
        Ok(Self::Local { router, rt })
    }

    fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        match self {
            Self::Local { router, rt } => {
                let ax_method = match method {
                    "GET" => Method::GET,
                    "POST" => Method::POST,
                    _ => return Err(format!("unsupported method: {method}")),
                };
                let (req_body, has_json) = match body {
                    Some(v) => {
                        let bytes = serde_json::to_vec(&v).map_err(|e| e.to_string())?;
                        (Body::from(bytes), true)
                    }
                    None => (Body::empty(), false),
                };
                let mut builder = Request::builder().method(ax_method).uri(path);
                if has_json {
                    builder = builder.header("content-type", "application/json");
                }
                let req = builder.body(req_body).map_err(|e| e.to_string())?;
                let router_clone = router.clone();
                let resp = match rt.block_on(async move { router_clone.oneshot(req).await }) {
                    Ok(r) => r,
                    Err(inf) => match inf {},
                };
                let status = resp.status();
                let bytes = rt
                    .block_on(async move { to_bytes(resp.into_body(), MAX_RESPONSE_BYTES).await })
                    .map_err(|e| e.to_string())?;
                if !status.is_success() {
                    let msg = String::from_utf8_lossy(&bytes);
                    return Err(format!("HTTP {}: {msg}", status.as_u16()));
                }
                if status == StatusCode::NO_CONTENT || bytes.is_empty() {
                    return Ok(json!({ "ok": true }));
                }
                serde_json::from_slice(&bytes).map_err(|e| format!("invalid JSON: {e}"))
            }
            Self::Remote { base_url } => {
                let url = format!("{}{path}", base_url.trim_end_matches('/'));
                let agent = ureq::Agent::new();
                let resp = match (method, body) {
                    ("GET", _) => agent.get(&url).call(),
                    ("POST", Some(val)) => agent.post(&url).send_json(val),
                    ("POST", None) => agent.post(&url).call(),
                    _ => return Err(format!("unsupported method: {method}")),
                };
                match resp {
                    Ok(ok) => ok
                        .into_json::<Value>()
                        .map_err(|e| format!("failed to parse JSON response: {e}")),
                    Err(ureq::Error::Status(code, r)) => {
                        let text = r.into_string().unwrap_or_default();
                        Err(format!("HTTP {code}: {text}"))
                    }
                    Err(err) => Err(err.to_string()),
                }
            }
        }
    }
}

pub fn run_stdio(data_dir: Option<PathBuf>, server: &str) -> Result<(), String> {
    let backend = match data_dir {
        Some(dir) => {
            let state = FactoryState::open(&dir).map_err(|e| e.body.message)?;
            McpBackend::from_state(state)?
        }
        None => McpBackend::Remote {
            base_url: server.to_owned(),
        },
    };
    let stdin = io::stdin();
    let stdout = io::stdout();
    serve_reader_writer(&backend, stdin.lock(), stdout.lock())
}

fn serve_reader_writer<R: BufRead, W: Write>(
    backend: &McpBackend,
    reader: R,
    mut writer: W,
) -> Result<(), String> {
    for line_res in reader.lines() {
        let line = line_res.map_err(|e| e.to_string())?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {err}") }
                });
                write_frame(&mut writer, &resp)?;
                continue;
            }
        };

        // Notifications have no `id` and must not elicit a response.
        if req.id.is_none() || req.method == "notifications/initialized" {
            continue;
        }
        let id = req.id.unwrap_or(Value::Null);
        let resp = match req.method.as_str() {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "bimbo-factory-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => handle_tools_call(backend, id, &req.params),
            other => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {other}") }
            }),
        };
        write_frame(&mut writer, &resp)?;
    }
    Ok(())
}

fn write_frame<W: Write>(writer: &mut W, value: &Value) -> Result<(), String> {
    let encoded = serde_json::to_string(value).map_err(|e| e.to_string())?;
    writer
        .write_all(encoded.as_bytes())
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush())
        .map_err(|e| e.to_string())
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("missing required string argument '{key}'"))
}

fn req_u64(args: &Value, key: &str) -> Result<u64, String> {
    args.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing required integer argument '{key}'"))
}

fn handle_tools_call(backend: &McpBackend, id: Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32602, "message": "missing tool name" }
        });
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let result = dispatch_tool(backend, name, &args);
    match result {
        Ok(val) => {
            let text = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text }],
                    "structuredContent": val
                }
            })
        }
        Err(err) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "isError": true,
                "content": [{ "type": "text", "text": err }]
            }
        }),
    }
}

fn dispatch_tool(backend: &McpBackend, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_repos" => backend.request("GET", "/factory/api/v1/repos", None),
        "get_repo" => {
            let slug = req_str(args, "slug")?;
            backend.request("GET", &format!("/factory/api/v1/repos/{slug}"), None)
        }
        "list_mrs" => {
            let slug = req_str(args, "slug")?;
            backend.request("GET", &format!("/factory/api/v1/repos/{slug}/mrs"), None)
        }
        "get_mr" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            backend.request(
                "GET",
                &format!("/factory/api/v1/repos/{slug}/mrs/{number}"),
                None,
            )
        }
        "run_pipeline" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            backend.request(
                "POST",
                &format!("/factory/api/v1/repos/{slug}/mrs/{number}/check"),
                None,
            )
        }
        "check_norms" => {
            let slug = req_str(args, "slug")?;
            let r = req_str(args, "ref")?;
            backend.request(
                "GET",
                &format!("/factory/api/v1/repos/{slug}/commits/{r}/norms"),
                None,
            )
        }
        "list_opening_tasks" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            backend.request(
                "GET",
                &format!("/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks"),
                None,
            )
        }
        "generate_opening_tasks" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            let mut body = serde_json::Map::new();
            if let Some(m) = args.get("marginM").and_then(Value::as_f64) {
                body.insert("marginM".to_owned(), json!(m));
            }
            if let Some(actor) = args.get("actor").and_then(Value::as_str) {
                body.insert("actor".to_owned(), json!(actor));
            }
            backend.request(
                "POST",
                &format!("/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks/generate"),
                Some(Value::Object(body)),
            )
        }
        "decide_opening_task" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            let task_id = req_str(args, "taskId")?;
            let status = req_str(args, "status")?;
            let mut body = serde_json::Map::new();
            body.insert("status".to_owned(), json!(status));
            if let Some(decided_by) = args.get("decidedBy").and_then(Value::as_str) {
                body.insert("decidedBy".to_owned(), json!(decided_by));
            }
            if let Some(comment) = args.get("comment").and_then(Value::as_str) {
                body.insert("comment".to_owned(), json!(comment));
            }
            backend.request(
                "POST",
                &format!(
                    "/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks/{task_id}/decision"
                ),
                Some(Value::Object(body)),
            )
        }
        "apply_opening_tasks" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            let mut body = serde_json::Map::new();
            if let Some(actor) = args.get("actor").and_then(Value::as_str) {
                body.insert("actor".to_owned(), json!(actor));
            }
            if let Some(commit) = args.get("commit").and_then(Value::as_bool) {
                body.insert("commit".to_owned(), json!(commit));
            }
            backend.request(
                "POST",
                &format!("/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks/apply"),
                Some(Value::Object(body)),
            )
        }
        "sync_branch" => {
            let slug = req_str(args, "slug")?;
            let branch = req_str(args, "branch")?;
            let mut body = serde_json::Map::new();
            body.insert("branch".to_owned(), json!(branch));
            if let Some(target) = args.get("target").and_then(Value::as_str) {
                body.insert("target".to_owned(), json!(target));
            }
            if let Some(author) = args.get("author").and_then(Value::as_str) {
                body.insert("author".to_owned(), json!(author));
            }
            backend.request(
                "POST",
                &format!("/factory/api/v1/repos/{slug}/branches/sync"),
                Some(Value::Object(body)),
            )
        }
        "add_review_thread" => {
            let slug = req_str(args, "slug")?;
            let number = req_u64(args, "number")?;
            let title = req_str(args, "title")?;
            let body_text = req_str(args, "body")?;
            let author = args
                .get("author")
                .and_then(Value::as_str)
                .unwrap_or("mcp-agent");
            let severity = args
                .get("severity")
                .and_then(Value::as_str)
                .unwrap_or("info");
            let entity_ids = args.get("entityIds").cloned().unwrap_or_else(|| json!([]));
            let mut anchor = serde_json::Map::new();
            anchor.insert("entityIds".to_owned(), entity_ids);
            if let Some(pt) = args.get("point") {
                anchor.insert("point".to_owned(), pt.clone());
            }
            if let Some(sid) = args.get("storeyId") {
                anchor.insert("storeyId".to_owned(), sid.clone());
            }
            backend.request(
                "POST",
                &format!("/factory/api/v1/repos/{slug}/mrs/{number}/threads"),
                Some(json!({
                    "title": title,
                    "body": body_text,
                    "author": author,
                    "severity": severity,
                    "anchor": Value::Object(anchor)
                })),
            )
        }
        _ => Err(format!("unknown tool: {name}")),
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "list_repos",
            "description": "Список объектов (BIM-репозиториев) в Factory.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "get_repo",
            "description": "Детали объекта: ветки, недавние коммиты, стандарты и показатели main.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string" } },
                "required": ["slug"]
            }
        }),
        json!({
            "name": "list_mrs",
            "description": "Список запросов на слияние (MR) по объекту.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string" } },
                "required": ["slug"]
            }
        }),
        json!({
            "name": "get_mr",
            "description": "Детали MR: diff, ТЭП, коллизии, замечания и статус проверок.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string" }, "number": { "type": "integer" } },
                "required": ["slug", "number"]
            }
        }),
        json!({
            "name": "run_pipeline",
            "description": "Запустить CI и нормативные проверки (5 гейтов) для MR.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string" }, "number": { "type": "integer" } },
                "required": ["slug", "number"]
            }
        }),
        json!({
            "name": "check_norms",
            "description": "Расчёт инженерных норм (Инсоляция, КЕО, Пожарка, Паркинг) на коммите или ветке.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string" }, "ref": { "type": "string" } },
                "required": ["slug", "ref"]
            }
        }),
        json!({
            "name": "list_opening_tasks",
            "description": "Список заданий на отверстия (MEP × Стены/Перекрытия) для MR.",
            "inputSchema": {
                "type": "object",
                "properties": { "slug": { "type": "string" }, "number": { "type": "integer" } },
                "required": ["slug", "number"]
            }
        }),
        json!({
            "name": "generate_opening_tasks",
            "description": "Автоматически сформировать задания на отверстия по пересечениям ОВ/ВК со стенами и перекрытиями.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "slug": { "type": "string" },
                    "number": { "type": "integer" },
                    "marginM": { "type": "number" },
                    "actor": { "type": "string" }
                },
                "required": ["slug", "number"]
            }
        }),
        json!({
            "name": "decide_opening_task",
            "description": "Согласовать или отклонить задание на отверстие (proposed | approved | rejected).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "slug": { "type": "string" },
                    "number": { "type": "integer" },
                    "taskId": { "type": "string" },
                    "status": { "type": "string", "enum": ["proposed", "approved", "rejected"] },
                    "decidedBy": { "type": "string" },
                    "comment": { "type": "string" }
                },
                "required": ["slug", "number", "taskId", "status"]
            }
        }),
        json!({
            "name": "apply_opening_tasks",
            "description": "Вырезать согласованные отверстия (OpeningKind::Void) в исходной ветке MR.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "slug": { "type": "string" },
                    "number": { "type": "integer" },
                    "actor": { "type": "string" },
                    "commit": { "type": "boolean" }
                },
                "required": ["slug", "number"]
            }
        }),
        json!({
            "name": "sync_branch",
            "description": "Подтянуть целевую ветку (обычно main) в рабочую ветку через 3-way merge.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "slug": { "type": "string" },
                    "branch": { "type": "string" },
                    "target": { "type": "string" },
                    "author": { "type": "string" }
                },
                "required": ["slug", "branch"]
            }
        }),
        json!({
            "name": "add_review_thread",
            "description": "Добавить замечание в обсуждение MR с опциональной 3D-привязкой.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "slug": { "type": "string" },
                    "number": { "type": "integer" },
                    "title": { "type": "string" },
                    "body": { "type": "string" },
                    "author": { "type": "string" },
                    "severity": { "type": "string", "enum": ["blocker", "warning", "suggestion", "info"] },
                    "entityIds": { "type": "array", "items": { "type": "string" } },
                    "point": { "type": "array", "items": { "type": "number" } },
                    "storeyId": { "type": "string" }
                },
                "required": ["slug", "number", "title", "body"]
            }
        }),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::io::Cursor;

    use factory_server::seed_demo_repo;

    use super::*;

    fn run_lines(backend: &McpBackend, requests: &[Value]) -> Vec<Value> {
        let mut input = String::new();
        for req in requests {
            input.push_str(&serde_json::to_string(req).unwrap());
            input.push('\n');
        }
        let mut out = Vec::new();
        serve_reader_writer(backend, Cursor::new(input.as_bytes()), &mut out).unwrap();
        let s = String::from_utf8(out).unwrap();
        s.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .collect()
    }

    #[test]
    fn mcp_initialize_and_tools_list_12_tools() {
        let state = FactoryState::in_memory().unwrap();
        let backend = McpBackend::from_state(state).unwrap();
        let responses = run_lines(
            &backend,
            &[
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            ],
        );
        assert_eq!(responses.len(), 2);
        assert_eq!(
            responses[0]["result"]["serverInfo"]["name"],
            "bimbo-factory-mcp"
        );
        let tools = responses[1]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 12);
    }

    #[test]
    fn mcp_local_calls_list_repos_check_norms_and_opening_tasks() {
        let state = FactoryState::in_memory().unwrap();
        seed_demo_repo(&state, false).unwrap();
        let backend = McpBackend::from_state(state).unwrap();
        let responses = run_lines(
            &backend,
            &[
                json!({
                    "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": { "name": "list_repos", "arguments": {} }
                }),
                json!({
                    "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                    "params": { "name": "check_norms", "arguments": { "slug": "jk-rechnoy", "ref": "main" } }
                }),
                json!({
                    "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                    "params": { "name": "list_opening_tasks", "arguments": { "slug": "jk-rechnoy", "number": 1 } }
                }),
            ],
        );
        assert_eq!(responses.len(), 3);
        let repos = responses[0]["result"]["structuredContent"]
            .as_array()
            .unwrap();
        assert_eq!(repos[0]["slug"], "jk-rechnoy");
        assert!(responses[1]["result"]["structuredContent"]["insolation"]["windows"].is_array());
        assert!(responses[2]["result"]["structuredContent"].is_array());
    }
}
