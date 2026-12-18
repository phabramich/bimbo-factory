//! Layer 4: Axum HTTP API and WebSocket live pub/sub server.

pub mod cache;
pub mod compression;
pub mod dto;
pub mod routes;
pub mod ws;

use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{any, get, post, put};
use axum::{Json, Router};
use bimbo_engine::{BimEngine, MAX_ASSET_BYTES};
use thiserror::Error;
use tokio::net::TcpListener;
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

pub use cache::{BinaryPayloadCache, CachedBinaryPayload};
pub use dto::{
    ApiErrorBody, AssetUploadQuery, CheckResponse, CommitIntentRequest, CommitIntentResponse,
    CommitPatchRequest, CompiledIntentSummary, CreateDocRequest, HealthResponse, ImportDocRequest,
    ImportQuery, InspectQuery, LogQuery, MissingAssetsResponse, PlanIntentRequest,
    PutAssetResponse, RenderPlanQuery, SchemaBundleResponse, SvgQuery, UndoRedoRequest,
    WsClientMessage, WsServerMessage,
};
pub use ws::WsHub;

#[derive(Debug, Error)]
pub enum ServerError {
    #[error("failed to bind TCP listener on {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error("server I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone)]
pub struct ServerState {
    pub engine: Arc<BimEngine>,
    pub ws_hub: WsHub,
    pub render_cache: Arc<BinaryPayloadCache>,
    pub heavy_semaphore: Arc<tokio::sync::Semaphore>,
}

fn default_render_cache() -> Arc<BinaryPayloadCache> {
    Arc::new(BinaryPayloadCache::new(32, 64 * 1024 * 1024))
}

fn default_heavy_semaphore() -> Arc<tokio::sync::Semaphore> {
    let permits = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4);
    Arc::new(tokio::sync::Semaphore::new(permits))
}

impl ServerState {
    pub fn new(engine: Arc<BimEngine>) -> Self {
        Self::with_ws_hub(engine, WsHub::new())
    }

    pub fn with_ws_hub(engine: Arc<BimEngine>, ws_hub: WsHub) -> Self {
        Self {
            engine,
            ws_hub,
            render_cache: default_render_cache(),
            heavy_semaphore: default_heavy_semaphore(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ServerConfig {
    pub viewer_dir: Option<PathBuf>,
}

async fn api_not_found() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        Json(ApiErrorBody {
            code: "NOT_FOUND".to_owned(),
            message: "API endpoint not found".to_owned(),
            errors: Vec::new(),
            details: None,
        }),
    )
}

pub fn build_router(engine: Arc<BimEngine>) -> Router {
    build_router_with_state(ServerState::new(engine))
}

pub fn build_router_with_state(state: ServerState) -> Router {
    build_router_with_viewer(state, None)
}

pub fn build_router_with_viewer(state: ServerState, viewer_dir: Option<PathBuf>) -> Router {
    let router = Router::new()
        .route("/health", get(routes::health))
        .route("/api/v1/schema", get(routes::get_schema))
        .route(
            "/api/v1/docs",
            get(routes::list_docs).post(routes::create_doc),
        )
        .route(
            "/api/v1/docs/import",
            post(routes::import_doc).layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
        )
        .route(
            "/api/v1/docs/{doc_id}",
            get(routes::get_doc).delete(routes::delete_doc),
        )
        .route("/api/v1/docs/{doc_id}/summary", get(routes::get_summary))
        .route("/api/v1/docs/{doc_id}/query", post(routes::query_entities))
        .route(
            "/api/v1/docs/{doc_id}/entities/{entity_id}",
            get(routes::inspect_entity),
        )
        .route("/api/v1/docs/{doc_id}/check", get(routes::check_doc))
        .route("/api/v1/docs/{doc_id}/norms", get(routes::get_norms))
        .route("/api/v1/docs/{doc_id}/log", get(routes::get_log))
        .route("/api/v1/docs/{doc_id}/plan", post(routes::plan_intent))
        .route(
            "/api/v1/docs/{doc_id}/commit/intent",
            post(routes::commit_intent),
        )
        .route(
            "/api/v1/docs/{doc_id}/commit/patch",
            post(routes::commit_patch),
        )
        .route("/api/v1/docs/{doc_id}/undo", post(routes::undo_doc))
        .route("/api/v1/docs/{doc_id}/redo", post(routes::redo_doc))
        .route(
            "/api/v1/docs/{doc_id}/render-plan",
            get(routes::get_render_plan),
        )
        .route(
            "/api/v1/docs/{doc_id}/render-plan.bin",
            get(routes::get_render_plan_binary),
        )
        .route(
            "/api/docs/{doc_id}/render-plan.bin",
            get(routes::get_render_plan_binary),
        )
        .route(
            "/api/v1/docs/{doc_id}/render-plan-diff.bin",
            get(routes::get_render_plan_diff_binary),
        )
        .route(
            "/api/docs/{doc_id}/render-plan-diff.bin",
            get(routes::get_render_plan_diff_binary),
        )
        .route(
            "/api/v1/docs/{doc_id}/storeys/{storey_id}/svg",
            get(routes::get_storey_svg),
        )
        .route(
            "/api/v1/docs/{doc_id}/missing-assets",
            get(routes::get_missing_assets),
        )
        .route(
            "/api/docs/{doc_id}/missing-assets",
            get(routes::get_missing_assets),
        )
        .route("/api/v1/docs/{doc_id}/clashes", get(routes::get_clashes))
        .route("/api/docs/{doc_id}/clashes", get(routes::get_clashes))
        .route(
            "/api/v1/docs/{doc_id}/systems/{system_id}/trace",
            get(routes::trace_mep_system),
        )
        .route(
            "/api/docs/{doc_id}/systems/{system_id}/trace",
            get(routes::trace_mep_system),
        )
        .route(
            "/api/v1/docs/{doc_id}/quantities",
            get(routes::get_quantities),
        )
        .route("/api/docs/{doc_id}/quantities", get(routes::get_quantities))
        .route("/api/v1/docs/{doc_id}/design", post(routes::design))
        .route(
            "/api/v1/docs/{doc_id}/coordination",
            get(routes::get_coordination),
        )
        .route(
            "/api/docs/{doc_id}/coordination",
            get(routes::get_coordination),
        )
        .route("/api/v1/docs/{doc_id}/export.glb", get(routes::export_glb))
        .route("/api/docs/{doc_id}/export.glb", get(routes::export_glb))
        .route("/api/v1/docs/{doc_id}/export.ifc", get(routes::export_ifc))
        .route("/api/docs/{doc_id}/export.ifc", get(routes::export_ifc))
        .route(
            "/api/v1/assets",
            post(routes::post_asset).layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
        )
        .route(
            "/api/assets",
            post(routes::post_asset).layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
        )
        .route(
            "/api/v1/assets/{format}",
            put(routes::put_asset)
                .get(routes::get_asset)
                .layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
        )
        .route(
            "/api/assets/{format}",
            put(routes::put_asset)
                .get(routes::get_asset)
                .layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
        )
        .route("/ws", get(ws::ws_handler))
        .route("/api", any(api_not_found))
        .route("/api/{*path}", any(api_not_found));

    let router = if let Some(dir) = viewer_dir {
        router.fallback_service(ServeDir::new(dir).append_index_html_on_directories(true))
    } else {
        router
    };

    router
        .layer(axum::middleware::from_fn(
            compression::gzip_response_middleware,
        ))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

pub async fn serve(engine: Arc<BimEngine>, addr: SocketAddr) -> Result<(), ServerError> {
    serve_with_shutdown(engine, addr, std::future::pending()).await
}

pub async fn serve_with_shutdown<F>(
    engine: Arc<BimEngine>,
    addr: SocketAddr,
    shutdown: F,
) -> Result<(), ServerError>
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_with_viewer(engine, addr, ServerConfig::default(), shutdown).await
}

pub async fn serve_with_viewer<F>(
    engine: Arc<BimEngine>,
    addr: SocketAddr,
    config: ServerConfig,
    shutdown: F,
) -> Result<(), ServerError>
where
    F: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|source| ServerError::Bind { addr, source })?;
    let router = build_router_with_viewer(ServerState::new(engine), config.viewer_dir);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use bimbo_engine::BimEngine;
    use bimbo_schema::{
        Entity, EntityMeta, MaterialCategory, MaterialEntity, PatchOp, PatchTransaction,
    };
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::oneshot;
    use tokio_tungstenite::tungstenite::Message as WsMsg;

    use super::*;

    struct HttpResponse {
        status: u16,
        headers: BTreeMap<String, String>,
        body: String,
    }

    struct HttpBytesResponse {
        status: u16,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    }

    async fn http_request_bytes(addr: SocketAddr, method: &str, path: &str) -> HttpBytesResponse {
        http_request_bytes_with_headers(addr, method, path, &[], None).await
    }

    async fn http_request_bytes_with_headers(
        addr: SocketAddr,
        method: &str,
        path: &str,
        extra_headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> HttpBytesResponse {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
        for (k, v) in extra_headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(payload) = body {
            req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        if let Some(payload) = body {
            stream.write_all(payload).await.unwrap();
        }
        stream.flush().await.unwrap();

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let split_pos = raw
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("missing HTTP header separator");
        let head = std::str::from_utf8(&raw[..split_pos]).unwrap();
        let body = raw[split_pos + 4..].to_vec();
        let mut lines = head.lines();
        let status_line = lines.next().unwrap();
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let mut headers: BTreeMap<String, String> = BTreeMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                headers
                    .entry(key)
                    .and_modify(|existing| {
                        existing.push_str(", ");
                        existing.push_str(val);
                    })
                    .or_insert_with(|| val.to_owned());
            }
        }
        HttpBytesResponse {
            status,
            headers,
            body,
        }
    }

    async fn http_request(
        addr: SocketAddr,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> HttpResponse {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let body_bytes = body
            .map(|v| serde_json::to_vec(v).unwrap())
            .unwrap_or_default();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n",
            body_bytes.len()
        );
        if body.is_some() {
            req.push_str("Content-Type: application/json\r\n");
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).await.unwrap();
        if !body_bytes.is_empty() {
            stream.write_all(&body_bytes).await.unwrap();
        }
        stream.flush().await.unwrap();

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let text = String::from_utf8(raw).unwrap();
        let (head, body_part) = text.split_once("\r\n\r\n").unwrap();
        let mut lines = head.lines();
        let status_line = lines.next().unwrap();
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let mut headers: BTreeMap<String, String> = BTreeMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                headers
                    .entry(key)
                    .and_modify(|existing| {
                        existing.push_str(", ");
                        existing.push_str(val);
                    })
                    .or_insert_with(|| val.to_owned());
            }
        }
        HttpResponse {
            status,
            headers,
            body: body_part.to_owned(),
        }
    }

    async fn spawn_test_server(state: ServerState) -> (SocketAddr, oneshot::Sender<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = oneshot::channel::<()>();
        let router = build_router_with_state(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });
        (addr, tx)
    }

    #[tokio::test]
    async fn full_http_and_ws_lifecycle() {
        let engine = Arc::new(BimEngine::in_memory());
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        // 1. Health & Schema
        let health = http_request(addr, "GET", "/health", None).await;
        assert_eq!(health.status, 200);
        let health_json: Value = serde_json::from_str(&health.body).unwrap();
        assert_eq!(health_json["ok"], true);
        assert_eq!(health_json["format"], "bimbo");
        assert_eq!(health_json["version"], bimbo_schema::BIMBO_VERSION);

        let schema = http_request(addr, "GET", "/api/v1/schema", None).await;
        assert_eq!(schema.status, 200);
        let schema_json: Value = serde_json::from_str(&schema.body).unwrap();
        assert!(schema_json["model"].is_object());
        assert!(schema_json["entity"].is_object());
        assert!(schema_json["patch"].is_object());
        assert!(schema_json["intent"].is_object());

        // 2. Create, list, get document
        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "doc-1", "name": "Demo House" })),
        )
        .await;
        assert_eq!(create.status, 201);
        let created_doc: Value = serde_json::from_str(&create.body).unwrap();
        assert_eq!(created_doc["id"], "doc-1");
        assert_eq!(created_doc["revision"], 0);

        let list = http_request(addr, "GET", "/api/v1/docs", None).await;
        assert_eq!(list.status, 200);
        let docs: Value = serde_json::from_str(&list.body).unwrap();
        assert_eq!(docs.as_array().unwrap().len(), 1);

        let snap = http_request(addr, "GET", "/api/v1/docs/doc-1", None).await;
        assert_eq!(snap.status, 200);
        let snap_json: Value = serde_json::from_str(&snap.body).unwrap();
        assert_eq!(snap_json["format"], "bimbo");

        // 3. Plan intent does not bump revision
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
                        "name": "W200",
                        "usage": "wall",
                        "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }]
                    }
                },
                {
                    "as": "$bldg",
                    "intent": { "type": "createBuilding", "name": "House" }
                },
                {
                    "as": "$st",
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
                        "storeyId": "$st",
                        "typeId": "$wt",
                        "name": "South Wall",
                        "start": [0.0, 0.0],
                        "end": [6.0, 0.0]
                    }
                }
            ]
        });

        let plan = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/plan",
            Some(&json!({ "intent": batch_intent })),
        )
        .await;
        assert_eq!(plan.status, 200);
        let plan_json: Value = serde_json::from_str(&plan.body).unwrap();
        assert_eq!(plan_json["createdIds"].as_array().unwrap().len(), 5);
        assert_eq!(engine.get_snapshot("doc-1").unwrap().revision, 0);

        // Invalid plan returns 422
        let bad_plan = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/plan",
            Some(&json!({ "intent": { "type": "deleteEntity", "id": "site:main" } })),
        )
        .await;
        assert_eq!(bad_plan.status, 422);

        // 4. Connect WebSocket subscriber
        let ws_url = format!("ws://{addr}/ws");
        let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();

        // Ping -> Pong
        ws_stream
            .send(WsMsg::Text(json!({ "type": "ping" }).to_string().into()))
            .await
            .unwrap();
        let pong_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let pong_json: Value = serde_json::from_str(&pong_raw.into_text().unwrap()).unwrap();
        assert_eq!(pong_json["type"], "pong");

        // Subscribe to missing doc -> NOT_FOUND error
        ws_stream
            .send(WsMsg::Text(
                json!({ "type": "subscribe", "docId": "missing" })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let err_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let err_json: Value = serde_json::from_str(&err_raw.into_text().unwrap()).unwrap();
        assert_eq!(err_json["type"], "error");
        assert_eq!(err_json["code"], "NOT_FOUND");

        // Subscribe to doc-1 -> snapshot
        ws_stream
            .send(WsMsg::Text(
                json!({ "type": "subscribe", "docId": "doc-1" })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let snap_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let ws_snap: Value = serde_json::from_str(&snap_raw.into_text().unwrap()).unwrap();
        assert_eq!(ws_snap["type"], "snapshot");
        assert_eq!(ws_snap["docId"], "doc-1");
        assert_eq!(ws_snap["model"]["revision"], 0);

        // 5. Commit intent -> 200 + WS changeSet
        let commit_resp = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/commit/intent",
            Some(&json!({
                "requestId": "req-1",
                "baseRevision": 0,
                "actor": "tester",
                "intent": batch_intent
            })),
        )
        .await;
        assert_eq!(commit_resp.status, 200);
        let commit_json: Value = serde_json::from_str(&commit_resp.body).unwrap();
        assert_eq!(commit_json["commit"]["status"], "committed");
        assert_eq!(commit_json["commit"]["changeSet"]["revision"], 1);
        let storey_id = commit_json["compiled"]["refMap"]["$st"]
            .as_str()
            .unwrap()
            .to_owned();
        let wall_id = commit_json["compiled"]["refMap"]["$wall"]
            .as_str()
            .unwrap()
            .to_owned();

        let cs_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let cs_json: Value = serde_json::from_str(&cs_raw.into_text().unwrap()).unwrap();
        assert_eq!(cs_json["type"], "changeSet");
        assert_eq!(cs_json["docId"], "doc-1");
        assert_eq!(cs_json["changeSet"]["revision"], 1);
        assert!(cs_json["invalidatedIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == wall_id.as_str()));

        // Stale baseRevision -> 409
        let stale = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/commit/intent",
            Some(&json!({
                "requestId": "req-stale",
                "baseRevision": 0,
                "intent": batch_intent
            })),
        )
        .await;
        assert_eq!(stale.status, 409);
        let stale_json: Value = serde_json::from_str(&stale.body).unwrap();
        assert_eq!(stale_json["status"], "conflict");
        assert_eq!(stale_json["currentRevision"], 1);

        // 6. Summary, query, inspect, check, log, render-plan, svg
        let summary = http_request(addr, "GET", "/api/v1/docs/doc-1/summary", None).await;
        assert_eq!(summary.status, 200);
        let summary_json: Value = serde_json::from_str(&summary.body).unwrap();
        assert_eq!(summary_json["revision"], 1);

        let query = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/query",
            Some(&json!({ "types": ["Wall"], "compact": true })),
        )
        .await;
        assert_eq!(query.status, 200);
        let query_json: Value = serde_json::from_str(&query.body).unwrap();
        assert_eq!(query_json["total"], 1);

        let inspect = http_request(
            addr,
            "GET",
            &format!("/api/v1/docs/doc-1/entities/{wall_id}?parent=true&type=true"),
            None,
        )
        .await;
        assert_eq!(inspect.status, 200);
        let inspect_json: Value = serde_json::from_str(&inspect.body).unwrap();
        assert_eq!(inspect_json["entity"]["id"], wall_id);
        assert!(inspect_json["parent"].is_object());
        assert!(inspect_json["typeEntity"].is_object());

        let check = http_request(addr, "GET", "/api/v1/docs/doc-1/check", None).await;
        assert_eq!(check.status, 200);
        let check_json: Value = serde_json::from_str(&check.body).unwrap();
        assert_eq!(check_json["revision"], 1);
        assert!(check_json["diagnostics"].is_array());

        let log = http_request(addr, "GET", "/api/v1/docs/doc-1/log?since=0&limit=10", None).await;
        assert_eq!(log.status, 200);
        let log_json: Value = serde_json::from_str(&log.body).unwrap();
        assert_eq!(log_json.as_array().unwrap().len(), 1);

        let rplan = http_request(
            addr,
            "GET",
            "/api/v1/docs/doc-1/render-plan?spaces=false&openings=true&grid=true",
            None,
        )
        .await;
        assert_eq!(rplan.status, 200);
        let rplan_json: Value = serde_json::from_str(&rplan.body).unwrap();
        assert_eq!(rplan_json["revision"], 1);
        assert_eq!(rplan_json["meshes"].as_array().unwrap().len(), 1);

        let svg = http_request(
            addr,
            "GET",
            &format!("/api/v1/docs/doc-1/storeys/{storey_id}/svg?width=800&height=600"),
            None,
        )
        .await;
        assert_eq!(svg.status, 200);
        assert!(svg
            .headers
            .get("content-type")
            .unwrap()
            .starts_with("image/svg+xml"));
        assert!(svg.body.starts_with("<svg "));
        assert!(svg.body.ends_with("</svg>"));

        // 7. Commit raw patch -> 200 + WS changeSet
        let mut mat_map = BTreeMap::new();
        mat_map.insert(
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
        let patch_tx = PatchTransaction {
            id: "req-patch-1".into(),
            base_revision: 1,
            ops: vec![PatchOp::ReplaceEntities { entities: mat_map }],
        };
        let patch_resp = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/commit/patch",
            Some(&json!({
                "requestId": "req-patch-1",
                "actor": "tester",
                "transaction": patch_tx
            })),
        )
        .await;
        assert_eq!(patch_resp.status, 200);
        let cs2_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let cs2_json: Value = serde_json::from_str(&cs2_raw.into_text().unwrap()).unwrap();
        assert_eq!(cs2_json["changeSet"]["revision"], 2);

        // 8. Undo & Redo push changeSets
        let undo_resp = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/undo",
            Some(&json!({ "requestId": "req-undo-1", "baseRevision": 2 })),
        )
        .await;
        assert_eq!(undo_resp.status, 200);
        let cs3_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let cs3_json: Value = serde_json::from_str(&cs3_raw.into_text().unwrap()).unwrap();
        assert_eq!(cs3_json["changeSet"]["revision"], 3);
        assert_eq!(cs3_json["changeSet"]["kind"], "undo");

        let redo_resp = http_request(
            addr,
            "POST",
            "/api/v1/docs/doc-1/redo",
            Some(&json!({ "requestId": "req-redo-1", "baseRevision": 3 })),
        )
        .await;
        assert_eq!(redo_resp.status, 200);
        let cs4_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let cs4_json: Value = serde_json::from_str(&cs4_raw.into_text().unwrap()).unwrap();
        assert_eq!(cs4_json["changeSet"]["revision"], 4);
        assert_eq!(cs4_json["changeSet"]["kind"], "redo");

        // 9. Import & Delete
        let imported = http_request(
            addr,
            "POST",
            "/api/v1/docs/import",
            Some(&json!({ "id": "doc-copy", "model": snap_json })),
        )
        .await;
        assert_eq!(imported.status, 201);

        let del = http_request(addr, "DELETE", "/api/v1/docs/doc-copy", None).await;
        assert_eq!(del.status, 204);

        let after_del = http_request(addr, "GET", "/api/v1/docs/doc-copy", None).await;
        assert_eq!(after_del.status, 404);

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn ws_lagged_subscriber_receives_resync_required() {
        let engine = Arc::new(BimEngine::in_memory());
        engine
            .create_document(Some("lag-doc".into()), "Lag Test")
            .unwrap();
        let ws_hub = WsHub::with_capacity(1);
        let state = ServerState::with_ws_hub(Arc::clone(&engine), ws_hub.clone());
        let (addr, shutdown) = spawn_test_server(state).await;

        let ws_url = format!("ws://{addr}/ws");
        let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();

        ws_stream
            .send(WsMsg::Text(
                json!({ "type": "subscribe", "docId": "lag-doc" })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let snap_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let ws_snap: Value = serde_json::from_str(&snap_raw.into_text().unwrap()).unwrap();
        assert_eq!(ws_snap["type"], "snapshot");

        // Synchronously commit and broadcast 5 changeSets without yielding so the capacity-1
        // broadcast channel deterministically overflows and triggers RecvError::Lagged.
        for i in 0..5u64 {
            let mut mat_map = BTreeMap::new();
            let id = format!("mat:lag{i}");
            mat_map.insert(
                id.clone(),
                Arc::new(Entity::Material(MaterialEntity {
                    id,
                    name: format!("Mat {i}"),
                    parent: Some("site:main".into()),
                    meta: EntityMeta::default(),
                    category: MaterialCategory::Concrete,
                    color: "#BFBFBF".into(),
                    opacity: 1.0,
                    density_kg_m3: None,
                    thermal_conductivity_wmk: None,
                    fire_class: None,
                    strength_grade: None,
                })),
            );
            let tx = PatchTransaction {
                id: format!("lag-req-{i}"),
                base_revision: i,
                ops: vec![PatchOp::ReplaceEntities { entities: mat_map }],
            };
            let res = engine
                .commit_patch(
                    "lag-doc",
                    &format!("lag-req-{i}"),
                    tx,
                    bimbo_engine::CommitMetadata::default(),
                )
                .unwrap();
            let bimbo_engine::CommitResult::Committed { change_set, .. } = res else {
                panic!("expected Committed");
            };
            ws_hub.broadcast_change_set("lag-doc", &change_set, Vec::new());
        }

        let mut saw_resync = false;
        for _ in 0..10 {
            match tokio::time::timeout(Duration::from_millis(500), ws_stream.next()).await {
                Ok(Some(Ok(msg))) => {
                    if let Ok(text) = msg.into_text() {
                        let val: Value = serde_json::from_str(&text).unwrap();
                        if val["type"] == "resyncRequired" {
                            assert_eq!(val["docId"], "lag-doc");
                            assert_eq!(val["currentRevision"], 5);
                            saw_resync = true;
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
        assert!(
            saw_resync,
            "expected resyncRequired message on lagged broadcast"
        );

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn serve_with_shutdown_stops_cleanly() {
        let engine = Arc::new(BimEngine::in_memory());
        let (tx, rx) = oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            serve_with_shutdown(engine, "127.0.0.1:0".parse().unwrap(), async {
                let _ = rx.await;
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send(()).unwrap();
        let res = tokio::time::timeout(Duration::from_secs(2), handle)
            .await
            .unwrap()
            .unwrap();
        assert!(res.is_ok());
    }

    #[tokio::test]
    async fn v02_import_migrate_query_filters_and_ws_invalidated_ids() {
        let engine = Arc::new(BimEngine::in_memory());
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        // 1. Import legacy v0.1.0 document with ?migrate=true
        let v01_doc = json!({
            "format": "bimbo",
            "version": "0.1.0",
            "revision": 0,
            "roots": ["site:main"],
            "entities": {
                "site:main": {
                    "type": "Site",
                    "id": "site:main",
                    "name": "Legacy Site",
                    "parent": null,
                    "boundary": {
                        "outer": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]
                    }
                },
                "mat:1": {
                    "type": "Material",
                    "id": "mat:1",
                    "name": "Concrete",
                    "parent": "site:main",
                    "category": "concrete",
                    "color": "#BFBFBF",
                    "opacity": 1.0
                },
                "wt:1": {
                    "type": "WallType",
                    "id": "wt:1",
                    "name": "W200",
                    "parent": "site:main",
                    "layers": [{ "materialId": "mat:1", "thickness": 0.2, "role": "structure" }]
                }
            }
        });
        let mig_resp = http_request(
            addr,
            "POST",
            "/api/v1/docs/import?migrate=true",
            Some(&json!({ "id": "legacy-doc", "model": v01_doc })),
        )
        .await;
        assert_eq!(mig_resp.status, 201, "body: {}", mig_resp.body);

        let snap = http_request(addr, "GET", "/api/v1/docs/legacy-doc", None).await;
        assert_eq!(snap.status, 200);
        let snap_json: Value = serde_json::from_str(&snap.body).unwrap();
        assert_eq!(snap_json["version"], bimbo_schema::BIMBO_VERSION);
        assert_eq!(snap_json["entities"]["wt:1"]["type"], "AssemblyType");

        // 2. Test v0.2 query filters + WS invalidatedIds on storey resize / ToStorey wall
        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "inv-doc", "name": "Invalidation Test" })),
        )
        .await;
        assert_eq!(create.status, 201);

        let ws_url = format!("ws://{addr}/ws");
        let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        ws_stream
            .send(WsMsg::Text(
                json!({ "type": "subscribe", "docId": "inv-doc" })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let _snap = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();

        let setup = http_request(
            addr,
            "POST",
            "/api/v1/docs/inv-doc/commit/intent",
            Some(&json!({
                "requestId": "inv-1",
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
                            "as": "$asm",
                            "intent": {
                                "type": "createAssemblyType",
                                "name": "W200",
                                "usage": "wall",
                                "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }]
                            }
                        },
                        {
                            "as": "$bldg",
                            "intent": { "type": "createBuilding", "name": "B" }
                        },
                        {
                            "as": "$sec",
                            "intent": { "type": "createSection", "buildingId": "$bldg", "name": "Sec 1" }
                        },
                        {
                            "as": "$s1",
                            "intent": {
                                "type": "createStorey",
                                "sectionId": "$sec",
                                "name": "L1",
                                "elevation": 0.0,
                                "height": 3.0
                            }
                        },
                        {
                            "as": "$s2",
                            "intent": {
                                "type": "createStorey",
                                "sectionId": "$sec",
                                "name": "L2",
                                "elevation": 3.0,
                                "height": 3.0
                            }
                        },
                        {
                            "as": "$wall",
                            "intent": {
                                "type": "createWall",
                                "storeyId": "$s1",
                                "typeId": "$asm",
                                "name": "Spanning Wall",
                                "start": [0.0, 0.0],
                                "end": [5.0, 0.0],
                                "span": { "mode": "toStorey", "topStoreyId": "$s2", "topOffset": 0.0 },
                                "structural": true,
                                "meta": { "mark": "W-101" }
                            }
                        },
                        {
                            "as": "$sp",
                            "intent": {
                                "type": "createSpace",
                                "storeyId": "$s1",
                                "name": "Room 1",
                                "function": "living",
                                "geometry": {
                                    "kind": "polygon",
                                    "outer": [[0.2, 0.2], [4.8, 0.2], [4.8, 4.8], [0.2, 4.8]]
                                }
                            }
                        },
                        {
                            "as": "$zone",
                            "intent": {
                                "type": "createZone",
                                "buildingId": "$bldg",
                                "name": "Apt 1",
                                "kind": "apartment",
                                "spaceIds": ["$sp"]
                            }
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(setup.status, 200, "body: {}", setup.body);
        let setup_json: Value = serde_json::from_str(&setup.body).unwrap();
        let sec_id = setup_json["compiled"]["refMap"]["$sec"]
            .as_str()
            .unwrap()
            .to_owned();
        let s2_id = setup_json["compiled"]["refMap"]["$s2"]
            .as_str()
            .unwrap()
            .to_owned();
        let wall_id = setup_json["compiled"]["refMap"]["$wall"]
            .as_str()
            .unwrap()
            .to_owned();
        let sp_id = setup_json["compiled"]["refMap"]["$sp"]
            .as_str()
            .unwrap()
            .to_owned();
        let zone_id = setup_json["compiled"]["refMap"]["$zone"]
            .as_str()
            .unwrap()
            .to_owned();

        // Consume rev 1 WS changeSet
        let _cs1 = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();

        // Query with sectionId, mark, structuralOnly, and zoneId
        let q_wall = http_request(
            addr,
            "POST",
            "/api/v1/docs/inv-doc/query",
            Some(&json!({
                "sectionId": sec_id,
                "mark": "W-101",
                "structuralOnly": true,
                "compact": true
            })),
        )
        .await;
        assert_eq!(q_wall.status, 200);
        let q_wall_json: Value = serde_json::from_str(&q_wall.body).unwrap();
        assert_eq!(q_wall_json["total"], 1);
        assert_eq!(q_wall_json["items"][0]["id"], wall_id);

        let q_zone = http_request(
            addr,
            "POST",
            "/api/v1/docs/inv-doc/query",
            Some(&json!({ "zoneId": zone_id, "compact": true })),
        )
        .await;
        assert_eq!(q_zone.status, 200);
        let q_zone_json: Value = serde_json::from_str(&q_zone.body).unwrap();
        assert_eq!(q_zone_json["total"], 1);
        assert_eq!(q_zone_json["items"][0]["id"], sp_id);

        // Resize storey $s2 -> $wall is ToStorey bound to $s2 so WS changeSet.invalidatedIds contains $wall
        let resize = http_request(
            addr,
            "POST",
            "/api/v1/docs/inv-doc/commit/intent",
            Some(&json!({
                "requestId": "inv-2",
                "baseRevision": 1,
                "intent": {
                    "type": "resizeStorey",
                    "storeyId": s2_id,
                    "newElevation": 3.5,
                    "mode": "strict"
                }
            })),
        )
        .await;
        assert_eq!(resize.status, 200, "body: {}", resize.body);
        let cs2_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let cs2_json: Value = serde_json::from_str(&cs2_raw.into_text().unwrap()).unwrap();
        let invalidated = cs2_json["invalidatedIds"].as_array().unwrap();
        assert!(
            invalidated.iter().any(|v| v == wall_id.as_str()),
            "expected wall_id '{wall_id}' in invalidatedIds: {cs2_json}"
        );

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn v03_asset_upload_download_and_missing_assets() {
        let engine = Arc::new(BimEngine::in_memory());
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        let mut stream_bad = TcpStream::connect(addr).await.unwrap();
        let bad_req = format!(
            "PUT /api/assets/glb HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 4\r\n\r\nNOPE"
        );
        stream_bad.write_all(bad_req.as_bytes()).await.unwrap();
        let mut raw_bad = Vec::new();
        stream_bad.read_to_end(&mut raw_bad).await.unwrap();
        let bad_text = String::from_utf8(raw_bad).unwrap();
        assert!(bad_text.starts_with("HTTP/1.1 400 "));

        let glb = b"glTF\x02\x00\x00\x00test-glb-binary";
        let mut stream_put = TcpStream::connect(addr).await.unwrap();
        let put_head = format!(
            "PUT /api/assets/glb HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            glb.len()
        );
        stream_put.write_all(put_head.as_bytes()).await.unwrap();
        stream_put.write_all(glb).await.unwrap();
        let mut raw_put = Vec::new();
        stream_put.read_to_end(&mut raw_put).await.unwrap();
        let put_text = String::from_utf8(raw_put).unwrap();
        let (_, put_body) = put_text.split_once("\r\n\r\n").unwrap();
        let put_json: Value = serde_json::from_str(put_body).unwrap();
        let sha = put_json["sha256"].as_str().unwrap().to_owned();
        assert_eq!(put_json["byteLen"], glb.len());
        assert_eq!(put_json["format"], "glb");

        // GET /api/assets/{sha}
        let mut stream_get = TcpStream::connect(addr).await.unwrap();
        let get_req =
            format!("GET /api/assets/{sha} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream_get.write_all(get_req.as_bytes()).await.unwrap();
        let mut raw_get = Vec::new();
        stream_get.read_to_end(&mut raw_get).await.unwrap();
        let split_pos = raw_get.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let get_headers = String::from_utf8_lossy(&raw_get[..split_pos]).to_ascii_lowercase();
        assert!(get_headers.contains("content-type: model/gltf-binary"));
        assert_eq!(&raw_get[(split_pos + 4)..], glb);

        // Create doc with FamilyType referencing uploaded sha + missing sha
        let missing_sha = "e".repeat(64);
        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "asset-doc", "name": "Assets Doc" })),
        )
        .await;
        assert_eq!(create.status, 201);

        let commit = http_request(
            addr,
            "POST",
            "/api/v1/docs/asset-doc/commit/intent",
            Some(&json!({
                "requestId": "req-asset-1",
                "baseRevision": 0,
                "intent": {
                    "type": "batch",
                    "items": [
                        {
                            "intent": {
                                "type": "createFamilyType",
                                "name": "Uploaded Chair",
                                "category": "furniture",
                                "shape": {
                                    "kind": "meshRef",
                                    "sha256": sha,
                                    "format": "glb",
                                    "bboxMin": [-0.3, -0.3, 0.0],
                                    "bboxMax": [0.3, 0.3, 0.9]
                                }
                            }
                        },
                        {
                            "intent": {
                                "type": "createFamilyType",
                                "name": "Missing Lamp",
                                "category": "lighting",
                                "shape": {
                                    "kind": "meshRef",
                                    "sha256": missing_sha,
                                    "format": "glb",
                                    "bboxMin": [-0.2, -0.2, 0.0],
                                    "bboxMax": [0.2, 0.2, 0.3]
                                }
                            }
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(commit.status, 200, "body: {}", commit.body);

        let missing_resp =
            http_request(addr, "GET", "/api/docs/asset-doc/missing-assets", None).await;
        assert_eq!(missing_resp.status, 200);
        let missing_json: Value = serde_json::from_str(&missing_resp.body).unwrap();
        assert_eq!(missing_json["missingAssets"], json!([missing_sha]));

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn v04_mep_clashes_trace_and_domain_query() {
        let engine = Arc::new(BimEngine::in_memory());
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "mep-http", "name": "MEP HTTP" })),
        )
        .await;
        assert_eq!(create.status, 201);

        let commit = http_request(
            addr,
            "POST",
            "/api/v1/docs/mep-http/commit/intent",
            Some(&json!({
                "requestId": "req-mep-http-1",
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
            })),
        )
        .await;
        assert_eq!(commit.status, 200, "body: {}", commit.body);
        let commit_json: Value = serde_json::from_str(&commit.body).unwrap();
        let sys_id = commit_json["compiled"]["refMap"]["$sys"]
            .as_str()
            .unwrap()
            .to_owned();

        let query_resp = http_request(
            addr,
            "POST",
            "/api/v1/docs/mep-http/query",
            Some(&json!({
                "systemId": sys_id,
                "domain": "coldWater",
                "types": ["MepSegment"]
            })),
        )
        .await;
        assert_eq!(query_resp.status, 200);
        let q_json: Value = serde_json::from_str(&query_resp.body).unwrap();
        assert_eq!(q_json["total"], 2);

        let clashes_resp = http_request(
            addr,
            "GET",
            "/api/v1/docs/mep-http/clashes?clearance=0.0",
            None,
        )
        .await;
        assert_eq!(clashes_resp.status, 200, "body: {}", clashes_resp.body);
        let clashes_json: Value = serde_json::from_str(&clashes_resp.body).unwrap();
        assert_eq!(clashes_json["total"], 1);
        assert_eq!(clashes_json["revision"], q_json["revision"]);
        assert_eq!(clashes_json["clashes"][0]["kind"], "mepStructural");

        let trace_resp = http_request(
            addr,
            "GET",
            &format!("/api/v1/docs/mep-http/systems/{sys_id}/trace"),
            None,
        )
        .await;
        assert_eq!(trace_resp.status, 200, "body: {}", trace_resp.body);
        let trace_json: Value = serde_json::from_str(&trace_resp.body).unwrap();
        assert_eq!(trace_json["isConnected"], true);
        assert_eq!(trace_json["nodeCount"], 3);
        assert_eq!(trace_json["segmentCount"], 2);

        let response = http_request(addr, "GET", "/api/v1/docs/mep-http/coordination", None).await;
        assert_eq!(response.status, 200);
        let report: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(report["revision"], 1);
        assert_eq!(report["systems"][0]["id"], sys_id);
        assert_eq!(report["systems"][0]["domain"], "coldWater");
        assert_eq!(
            report["systems"][0]["connectedComponents"],
            trace_json["connectedComponents"]
        );
        assert_eq!(report["systems"][0]["lengthM"], trace_json["totalLengthM"]);
        assert_eq!(report["systems"][0]["runs"][0]["count"], 2);
        assert_eq!(
            report["structuralIds"][0],
            commit_json["compiled"]["refMap"]["$beam"]
        );
        let response = http_request(
            addr,
            "GET",
            "/api/v1/docs/mep-http/coordination?phaseId=missing",
            None,
        )
        .await;
        assert_eq!(response.status, 400);

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn v05_phase_quantities_and_render_plan_rebar() {
        let engine = Arc::new(BimEngine::in_memory());
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "v05-http", "name": "V05 HTTP" })),
        )
        .await;
        assert_eq!(create.status, 201);

        let commit = http_request(
            addr,
            "POST",
            "/api/v1/docs/v05-http/commit/intent",
            Some(&json!({
                "requestId": "req-v05-http",
                "baseRevision": 0,
                "intent": {
                    "type": "batch",
                    "items": [
                        { "as": "$mat", "intent": { "type": "createMaterial", "name": "Steel", "category": "steel", "color": "#888888", "opacity": 1.0, "densityKgM3": 7850.0 } },
                        { "as": "$at", "intent": { "type": "createAssemblyType", "name": "Slab 200", "usage": "slab", "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }] } },
                        { "as": "$ph1", "intent": { "type": "createPhase", "name": "Existing", "order": 1, "kind": "existing" } },
                        { "as": "$ph2", "intent": { "type": "createPhase", "name": "New", "order": 2, "kind": "newConstruction" } },
                        { "as": "$bldg", "intent": { "type": "createBuilding", "name": "B1", "kind": "residential" } },
                        { "as": "$s1", "intent": { "type": "createStorey", "buildingId": "$bldg", "name": "L1", "elevation": 0.0, "height": 3.0, "kind": "ground" } },
                        {
                            "as": "$slab",
                            "intent": {
                                "type": "createSlab",
                                "storeyId": "$s1",
                                "typeId": "$at",
                                "name": "Floor 1",
                                "kind": "floor",
                                "structural": true,
                                "geometry": { "kind": "polygon", "outer": [[0.0, 0.0], [5.0, 0.0], [5.0, 4.0], [0.0, 4.0]], "holes": [] },
                                "elevationOffset": 0.0,
                                "meta": { "phase": { "createdPhaseId": "$ph1" } }
                            }
                        },
                        {
                            "as": "$rebar",
                            "intent": {
                                "type": "createReinforcement",
                                "hostId": "$slab",
                                "materialId": "$mat",
                                "diameter": 0.02,
                                "grade": "B500B",
                                "spec": { "kind": "barSet", "path": [{ "kind": "line", "start": [0.5, 0.5, -0.1], "end": [4.5, 0.5, -0.1] }], "bendRadius": 0.04 },
                                "meta": { "phase": { "createdPhaseId": "$ph2" } }
                            }
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(commit.status, 200, "body: {}", commit.body);
        let commit_json: Value = serde_json::from_str(&commit.body).unwrap();
        let ph1_id = commit_json["compiled"]["refMap"]["$ph1"]
            .as_str()
            .unwrap()
            .to_owned();
        let ph2_id = commit_json["compiled"]["refMap"]["$ph2"]
            .as_str()
            .unwrap()
            .to_owned();

        // Query at ph1 excludes $rebar; query at ph2 includes $rebar
        let q1 = http_request(
            addr,
            "POST",
            &format!("/api/v1/docs/v05-http/query?asOfPhaseId={ph1_id}"),
            Some(&json!({ "types": ["Reinforcement"] })),
        )
        .await;
        assert_eq!(q1.status, 200);
        assert_eq!(serde_json::from_str::<Value>(&q1.body).unwrap()["total"], 0);

        let qty2 = http_request(
            addr,
            "GET",
            &format!("/api/docs/v05-http/quantities?asOfPhaseId={ph2_id}"),
            None,
        )
        .await;
        assert_eq!(qty2.status, 200);
        let qty2_json: Value = serde_json::from_str(&qty2.body).unwrap();
        assert!((qty2_json["totalGrossFloorAreaM2"].as_f64().unwrap() - 20.0).abs() < 1e-6);
        assert!(qty2_json["rebarMassKg"].as_f64().unwrap() > 5.0);

        for (phase_id, expected_count) in [(&ph1_id, 1), (&ph2_id, 2)] {
            let response = http_request(
                addr,
                "GET",
                &format!("/api/v1/docs/v05-http/coordination?phaseId={phase_id}"),
                None,
            )
            .await;
            assert_eq!(response.status, 200);
            let report: Value = serde_json::from_str(&response.body).unwrap();
            assert_eq!(
                report["structuralIds"].as_array().unwrap().len(),
                expected_count
            );
        }

        // render-plan with includeRebar=true vs false
        let rp_no_rebar =
            http_request(addr, "GET", "/api/v1/docs/v05-http/render-plan", None).await;
        assert_eq!(rp_no_rebar.status, 200);
        let rp1: Value = serde_json::from_str(&rp_no_rebar.body).unwrap();
        assert!(rp1["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["entityType"] != "Reinforcement"));

        let rp_rebar = http_request(
            addr,
            "GET",
            &format!("/api/v1/docs/v05-http/render-plan?phaseId={ph2_id}&includeRebar=true"),
            None,
        )
        .await;
        assert_eq!(rp_rebar.status, 200);
        let rp2: Value = serde_json::from_str(&rp_rebar.body).unwrap();
        assert!(rp2["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["entityType"] == "Reinforcement"));

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn static_viewer_serves_index_and_api_404() {
        let dir = tempfile::tempdir().unwrap();
        let index_html = "<!doctype html><html><body>bimbo-viewer</body></html>";
        std::fs::write(dir.path().join("index.html"), index_html).unwrap();

        let engine = Arc::new(BimEngine::in_memory());
        let state = ServerState::new(engine);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = oneshot::channel::<()>();
        let router = build_router_with_viewer(state, Some(dir.path().to_path_buf()));
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = rx.await;
                })
                .await;
        });

        let root_resp = http_request(addr, "GET", "/", None).await;
        assert_eq!(root_resp.status, 200);
        assert_eq!(root_resp.body, index_html);

        let api_missing = http_request(addr, "GET", "/api/v1/does-not-exist", None).await;
        assert_eq!(api_missing.status, 404);
        let err_json: Value = serde_json::from_str(&api_missing.body).unwrap();
        assert_eq!(err_json["code"], "NOT_FOUND");

        let _ = tx.send(());
    }

    #[tokio::test]
    async fn render_plan_binary_endpoint_returns_valid_bmbp() {
        let engine = Arc::new(BimEngine::in_memory());
        let state = ServerState::new(engine);
        let (addr, shutdown) = spawn_test_server(state).await;

        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "bin-http", "name": "Binary Render Test" })),
        )
        .await;
        assert_eq!(create.status, 201);

        let commit = http_request(
            addr,
            "POST",
            "/api/v1/docs/bin-http/commit/intent",
            Some(&json!({
                "requestId": "req-bin-1",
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
                                "color": "#cccccc",
                                "opacity": 1.0
                            }
                        },
                        {
                            "as": "$wt",
                            "intent": {
                                "type": "createAssemblyType",
                                "name": "Wall 200",
                                "usage": "wall",
                                "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }]
                            }
                        },
                        {
                            "as": "$b",
                            "intent": { "type": "createBuilding", "name": "B1" }
                        },
                        {
                            "as": "$s",
                            "intent": {
                                "type": "createStorey",
                                "buildingId": "$b",
                                "name": "L1",
                                "elevation": 0.0,
                                "height": 3.0
                            }
                        },
                        {
                            "as": "$w",
                            "intent": {
                                "type": "createWall",
                                "storeyId": "$s",
                                "typeId": "$wt",
                                "name": "North Wall",
                                "start": [0.0, 0.0],
                                "end": [5.0, 0.0],
                                "height": 3.0
                            }
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(commit.status, 200, "body: {}", commit.body);
        let commit_json: Value = serde_json::from_str(&commit.body).unwrap();
        let wall_id = commit_json["compiled"]["refMap"]["$w"]
            .as_str()
            .unwrap()
            .to_owned();

        let bin_resp =
            http_request_bytes(addr, "GET", "/api/v1/docs/bin-http/render-plan.bin").await;
        assert_eq!(bin_resp.status, 200);
        assert_eq!(
            bin_resp.headers.get("content-type").map(String::as_str),
            Some("application/octet-stream")
        );
        assert!(bin_resp.body.starts_with(b"BMBP"));

        let decoded = bimbo_render_plan::decode_render_plan_binary(&bin_resp.body).unwrap();
        assert_eq!(decoded.revision, 1);
        assert_eq!(decoded.meshes.len(), 1);
        assert_eq!(decoded.meshes[0].name, "North Wall");
        assert!(!decoded.meshes[0].positions.is_empty());

        let alias_resp =
            http_request_bytes(addr, "GET", "/api/docs/bin-http/render-plan.bin").await;
        assert_eq!(alias_resp.status, 200);
        assert!(alias_resp.body.starts_with(b"BMBP"));

        // Update the wall in revision 2 and fetch an incremental diff since revision 1.
        let update = http_request(
            addr,
            "POST",
            "/api/v1/docs/bin-http/commit/intent",
            Some(&json!({
                "requestId": "req-bin-update",
                "baseRevision": 1,
                "intent": {
                    "type": "updateWall",
                    "id": wall_id,
                    "start": [0.0, 1.0],
                    "end": [5.0, 1.0]
                }
            })),
        )
        .await;
        assert_eq!(update.status, 200, "body: {}", update.body);

        let diff_resp = http_request_bytes(
            addr,
            "GET",
            "/api/v1/docs/bin-http/render-plan-diff.bin?sinceRevision=1",
        )
        .await;
        assert_eq!(diff_resp.status, 200, "status body: {:?}", diff_resp.body);
        let diff =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&diff_resp.body).unwrap();
        assert_eq!(diff.plan.revision, 2);
        assert_eq!(diff.metadata.base_revision, Some(1));
        assert!(diff.metadata.affected_entity_ids.contains(&wall_id));
        assert_eq!(diff.plan.world_aabb, None);
        assert_eq!(diff.plan.meshes.len(), 1);
        assert_eq!(diff.plan.meshes[0].entity_id, wall_id);

        // Deletion is represented by affected-id metadata plus omission from replacement meshes.
        let delete = http_request(
            addr,
            "POST",
            "/api/v1/docs/bin-http/commit/intent",
            Some(&json!({
                "requestId": "req-bin-delete",
                "baseRevision": 2,
                "intent": { "type": "deleteEntity", "id": wall_id, "cascade": true }
            })),
        )
        .await;
        assert_eq!(delete.status, 200, "body: {}", delete.body);

        let delete_diff_resp = http_request_bytes(
            addr,
            "GET",
            "/api/v1/docs/bin-http/render-plan-diff.bin?sinceRevision=2",
        )
        .await;
        assert_eq!(delete_diff_resp.status, 200);
        let delete_diff =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&delete_diff_resp.body)
                .unwrap();
        assert_eq!(delete_diff.plan.revision, 3);
        assert_eq!(delete_diff.metadata.base_revision, Some(2));
        assert!(delete_diff.metadata.affected_entity_ids.contains(&wall_id));
        assert!(!delete_diff
            .plan
            .meshes
            .iter()
            .any(|mesh| mesh.entity_id == wall_id));

        // Undo is just another append-only revision and therefore uses the same diff contract.
        let undo = http_request(
            addr,
            "POST",
            "/api/v1/docs/bin-http/undo",
            Some(&json!({ "requestId": "req-bin-undo", "baseRevision": 3 })),
        )
        .await;
        assert_eq!(undo.status, 200, "body: {}", undo.body);
        let undo_diff_resp = http_request_bytes(
            addr,
            "GET",
            "/api/v1/docs/bin-http/render-plan-diff.bin?sinceRevision=3",
        )
        .await;
        assert_eq!(undo_diff_resp.status, 200);
        let undo_diff =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&undo_diff_resp.body)
                .unwrap();
        assert_eq!(undo_diff.plan.revision, 4);
        assert!(undo_diff.metadata.affected_entity_ids.contains(&wall_id));
        assert!(undo_diff
            .plan
            .meshes
            .iter()
            .any(|mesh| mesh.entity_id == wall_id));

        // Opening deletion must invalidate its host wall even though only the pre-delete
        // reconstructed state still contains the opening's host reference.
        let create_opening = http_request(
            addr,
            "POST",
            "/api/v1/docs/bin-http/commit/intent",
            Some(&json!({
                "requestId": "req-bin-opening",
                "baseRevision": 4,
                "intent": {
                    "type": "createOpening",
                    "wallId": wall_id,
                    "name": "Door",
                    "kind": "door",
                    "offsetAlongAxis": 1.0,
                    "sillHeight": 0.0,
                    "width": 0.9,
                    "height": 2.1
                }
            })),
        )
        .await;
        assert_eq!(create_opening.status, 200, "body: {}", create_opening.body);
        let create_opening_json: Value = serde_json::from_str(&create_opening.body).unwrap();
        let opening_id = create_opening_json["compiled"]["createdIds"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let delete_opening = http_request(
            addr,
            "POST",
            "/api/v1/docs/bin-http/commit/intent",
            Some(&json!({
                "requestId": "req-bin-opening-delete",
                "baseRevision": 5,
                "intent": { "type": "deleteEntity", "id": opening_id, "cascade": true }
            })),
        )
        .await;
        assert_eq!(delete_opening.status, 200, "body: {}", delete_opening.body);
        let opening_diff_resp = http_request_bytes(
            addr,
            "GET",
            "/api/v1/docs/bin-http/render-plan-diff.bin?sinceRevision=5",
        )
        .await;
        assert_eq!(opening_diff_resp.status, 200);
        let opening_diff =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&opening_diff_resp.body)
                .unwrap();
        assert_eq!(opening_diff.plan.revision, 6);
        assert!(opening_diff
            .metadata
            .affected_entity_ids
            .contains(&opening_id));
        assert!(opening_diff.metadata.affected_entity_ids.contains(&wall_id));
        assert!(opening_diff
            .plan
            .meshes
            .iter()
            .any(|mesh| mesh.entity_id == wall_id));
        assert!(!opening_diff
            .plan
            .meshes
            .iter()
            .any(|mesh| mesh.entity_id == opening_id));

        let missing_since =
            http_request_bytes(addr, "GET", "/api/v1/docs/bin-http/render-plan-diff.bin").await;
        assert_eq!(missing_since.status, 400);
        let future_since = http_request_bytes(
            addr,
            "GET",
            "/api/v1/docs/bin-http/render-plan-diff.bin?sinceRevision=99",
        )
        .await;
        assert_eq!(future_since.status, 409);

        let _ = shutdown.send(());
    }

    fn gunzip_to_vec(compressed: &[u8]) -> Vec<u8> {
        use std::io::Read;
        let mut decoder = flate2::read::GzDecoder::new(compressed);
        let mut out = Vec::new();
        decoder.read_to_end(&mut out).unwrap();
        out
    }

    #[tokio::test]
    async fn render_plan_binary_v2_etag_304_and_gzip_negotiation() {
        let engine = Arc::new(BimEngine::in_memory());
        let state = ServerState::new(Arc::clone(&engine));
        let (addr, shutdown) = spawn_test_server(state).await;

        let create = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "v2-cache-doc", "name": "BMBP V2 Cache Test" })),
        )
        .await;
        assert_eq!(create.status, 201);

        let commit = http_request(
            addr,
            "POST",
            "/api/v1/docs/v2-cache-doc/commit/intent",
            Some(&json!({
                "requestId": "req-v2-1",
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
                                "color": "#8899aa",
                                "opacity": 1.0
                            }
                        },
                        {
                            "as": "$wt",
                            "intent": {
                                "type": "createAssemblyType",
                                "name": "Wall 200",
                                "usage": "wall",
                                "layers": [{ "materialId": "$mat", "thickness": 0.2, "role": "structure" }]
                            }
                        },
                        {
                            "as": "$pipe_prof",
                            "intent": {
                                "type": "createProfileType",
                                "name": "Pipe 100",
                                "usage": "pipe",
                                "profile": { "kind": "circle", "radius": 0.05 },
                                "materialId": "$mat"
                            }
                        },
                        { "as": "$b", "intent": { "type": "createBuilding", "name": "B1" } },
                        {
                            "as": "$s",
                            "intent": {
                                "type": "createStorey",
                                "buildingId": "$b",
                                "name": "L1",
                                "elevation": 0.0,
                                "height": 3.0
                            }
                        },
                        {
                            "as": "$w",
                            "intent": {
                                "type": "createWall",
                                "storeyId": "$s",
                                "typeId": "$wt",
                                "name": "Wall 1",
                                "start": [0.0, 0.0],
                                "end": [6.0, 0.0],
                                "height": 3.0
                            }
                        },
                        { "as": "$sys", "intent": { "type": "createMepSystem", "parentId": "$b", "name": "Water", "domain": "coldWater", "color": "#1e88e5" } },
                        {
                            "intent": {
                                "type": "routeMepPolyline",
                                "systemId": "$sys",
                                "kind": "pipe",
                                "typeId": "$pipe_prof",
                                "points": [[1.0, 1.0, 1.0], [4.0, 1.0, 1.0], [4.0, 4.0, 1.0]],
                                "storeyId": "$s"
                            }
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(commit.status, 200, "body: {}", commit.body);
        let commit_json: Value = serde_json::from_str(&commit.body).unwrap();
        let wall_id = commit_json["compiled"]["refMap"]["$w"]
            .as_str()
            .unwrap()
            .to_owned();

        // 1. Uncompressed v2 interactive request -> BMBP v2 magic + version 2 + ETag
        let path = "/api/v1/docs/v2-cache-doc/render-plan.bin?v=2&quality=interactive";
        let resp_raw = http_request_bytes(addr, "GET", path).await;
        assert_eq!(resp_raw.status, 200);
        assert_eq!(
            resp_raw.headers.get("content-type").map(String::as_str),
            Some("application/octet-stream")
        );
        assert_eq!(resp_raw.headers.get("content-encoding"), None);
        assert!(resp_raw
            .headers
            .get("vary")
            .unwrap()
            .to_ascii_lowercase()
            .contains("accept-encoding"));
        assert_eq!(
            resp_raw
                .headers
                .get("access-control-allow-origin")
                .map(String::as_str),
            Some("*")
        );
        let etag = resp_raw.headers.get("etag").expect("ETag header").clone();
        assert!(etag.starts_with('"') && etag.ends_with('"'));
        assert_eq!(etag.len(), 26);

        assert!(resp_raw.body.starts_with(b"BMBP"));
        let version = u32::from_le_bytes(resp_raw.body[4..8].try_into().unwrap());
        assert_eq!(version, bimbo_render_plan::BMBP_VERSION_V2);

        let decoded =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&resp_raw.body).unwrap();
        assert_eq!(decoded.plan.revision, 1);
        assert!(!decoded.plan.template_instances.is_empty());

        // 2. If-None-Match -> 304 Not Modified
        let resp_304 =
            http_request_bytes_with_headers(addr, "GET", path, &[("If-None-Match", &etag)], None)
                .await;
        assert_eq!(resp_304.status, 304);
        assert!(resp_304.body.is_empty());
        assert_eq!(
            resp_304.headers.get("etag").map(String::as_str),
            Some(etag.as_str())
        );
        assert!(resp_304
            .headers
            .get("vary")
            .unwrap()
            .to_ascii_lowercase()
            .contains("accept-encoding"));

        // 3. Accept-Encoding: gzip -> pre-compressed gzip cache hit
        let resp_gzip = http_request_bytes_with_headers(
            addr,
            "GET",
            path,
            &[("Accept-Encoding", "gzip, deflate")],
            None,
        )
        .await;
        assert_eq!(resp_gzip.status, 200);
        assert_eq!(
            resp_gzip
                .headers
                .get("content-encoding")
                .map(String::as_str),
            Some("gzip")
        );
        assert_eq!(
            resp_gzip.headers.get("etag").map(String::as_str),
            Some(etag.as_str())
        );
        assert_eq!(
            resp_gzip
                .headers
                .get("access-control-allow-origin")
                .map(String::as_str),
            Some("*")
        );
        let gunzipped = gunzip_to_vec(&resp_gzip.body);
        assert_eq!(gunzipped, resp_raw.body);

        // 4. Unsupported BMBP version -> 400
        let bad_v =
            http_request_bytes(addr, "GET", "/api/v1/docs/v2-cache-doc/render-plan.bin?v=3").await;
        assert_eq!(bad_v.status, 400);

        // 5. Mutating the doc updates revision -> old ETag misses, new ETag + diff v2 work
        let update = http_request(
            addr,
            "POST",
            "/api/v1/docs/v2-cache-doc/commit/intent",
            Some(&json!({
                "requestId": "req-v2-2",
                "baseRevision": 1,
                "intent": {
                    "type": "updateWall",
                    "id": wall_id,
                    "start": [0.0, 2.0],
                    "end": [6.0, 2.0]
                }
            })),
        )
        .await;
        assert_eq!(update.status, 200);

        let resp_rev2 =
            http_request_bytes_with_headers(addr, "GET", path, &[("If-None-Match", &etag)], None)
                .await;
        assert_eq!(resp_rev2.status, 200);
        let etag2 = resp_rev2.headers.get("etag").unwrap();
        assert_ne!(etag2, &etag);

        let diff_v2 = http_request_bytes(
            addr,
            "GET",
            "/api/v1/docs/v2-cache-doc/render-plan-diff.bin?sinceRevision=1&v=2&quality=interactive",
        )
        .await;
        assert_eq!(diff_v2.status, 200);
        assert!(diff_v2.body.starts_with(b"BMBP"));
        assert_eq!(
            u32::from_le_bytes(diff_v2.body[4..8].try_into().unwrap()),
            bimbo_render_plan::BMBP_VERSION_V2
        );
        let decoded_diff =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&diff_v2.body).unwrap();
        assert_eq!(decoded_diff.plan.revision, 2);
        assert!(decoded_diff.metadata.affected_entity_ids.contains(&wall_id));

        // 6. Deleting & recreating doc with same id invalidates cache
        let del = http_request(addr, "DELETE", "/api/v1/docs/v2-cache-doc", None).await;
        assert_eq!(del.status, 204);
        let recreate = http_request(
            addr,
            "POST",
            "/api/v1/docs",
            Some(&json!({ "id": "v2-cache-doc", "name": "Empty Recreated" })),
        )
        .await;
        assert_eq!(recreate.status, 201);
        let recreated_bin = http_request_bytes(addr, "GET", path).await;
        assert_eq!(recreated_bin.status, 200);
        let decoded_empty =
            bimbo_render_plan::decode_render_plan_binary(&recreated_bin.body).unwrap();
        assert_eq!(decoded_empty.revision, 0);
        assert!(decoded_empty.meshes.is_empty());

        let _ = shutdown.send(());
    }

    #[tokio::test]
    async fn ws_light_subscribe_sends_subscribed_and_receives_changesets() {
        let engine = Arc::new(BimEngine::in_memory());
        engine
            .create_document(Some("light-doc".into()), "Light Subscribe Test")
            .unwrap();
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        let ws_url = format!("ws://{addr}/ws");
        let (mut ws_stream, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();

        // Missing doc with light: true -> NOT_FOUND error
        ws_stream
            .send(WsMsg::Text(
                json!({ "type": "subscribe", "docId": "missing-doc", "light": true })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let err_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let err_json: Value = serde_json::from_str(&err_raw.into_text().unwrap()).unwrap();
        assert_eq!(err_json["type"], "error");
        assert_eq!(err_json["code"], "NOT_FOUND");

        // Light subscribe -> compact {"type":"subscribed","docId":"light-doc","revision":0}
        ws_stream
            .send(WsMsg::Text(
                json!({ "type": "subscribe", "docId": "light-doc", "light": true })
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        let sub_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let sub_text = sub_raw.into_text().unwrap();
        assert!(
            sub_text.len() < 100,
            "expected compact subscribed payload, got {} bytes: {sub_text}",
            sub_text.len()
        );
        let sub_json: Value = serde_json::from_str(&sub_text).unwrap();
        assert_eq!(sub_json["type"], "subscribed");
        assert_eq!(sub_json["docId"], "light-doc");
        assert_eq!(sub_json["revision"], 0);

        // Subsequent commit broadcasts changeSet to light subscriber
        let commit = http_request(
            addr,
            "POST",
            "/api/v1/docs/light-doc/commit/intent",
            Some(&json!({
                "requestId": "req-light-1",
                "baseRevision": 0,
                "intent": {
                    "type": "createMaterial",
                    "name": "Concrete",
                    "category": "concrete",
                    "color": "#cccccc",
                    "opacity": 1.0
                }
            })),
        )
        .await;
        assert_eq!(commit.status, 200);

        let cs_raw = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let cs_json: Value = serde_json::from_str(&cs_raw.into_text().unwrap()).unwrap();
        assert_eq!(cs_json["type"], "changeSet");
        assert_eq!(cs_json["docId"], "light-doc");
        assert_eq!(cs_json["changeSet"]["revision"], 1);

        let _ = shutdown.send(());
    }

    #[test]
    fn binary_payload_cache_lru_entry_and_byte_budget_eviction() {
        use axum::body::Bytes;
        use axum::http::{header, HeaderMap};

        let mk = |raw_len: usize, gzip_len: usize, tag: &str| CachedBinaryPayload {
            raw: Bytes::from(vec![b'a'; raw_len]),
            gzip: Bytes::from(vec![b'g'; gzip_len]),
            etag: format!("\"{tag}\""),
        };

        // 1. Entry count eviction with LRU promotion on get()
        let entry_cache = BinaryPayloadCache::new(2, 10_000);
        entry_cache.insert("k1".into(), mk(10, 5, "1"));
        entry_cache.insert("k2".into(), mk(10, 5, "2"));
        assert!(entry_cache.get("k1").is_some()); // promotes k1 above k2
        entry_cache.insert("k3".into(), mk(10, 5, "3"));
        assert!(entry_cache.get("k1").is_some());
        assert!(entry_cache.get("k2").is_none());
        assert!(entry_cache.get("k3").is_some());
        assert_eq!(entry_cache.len(), 2);

        // 2. Byte-budget eviction
        let byte_cache = BinaryPayloadCache::new(16, 100);
        byte_cache.insert("a".into(), mk(40, 20, "a")); // 60 bytes
        byte_cache.insert("b".into(), mk(30, 10, "b")); // 40 bytes -> total 100
        assert_eq!(byte_cache.total_bytes(), 100);
        byte_cache.insert("c".into(), mk(40, 20, "c")); // 60 bytes -> evicts "a" (60) -> 40 + 60 = 100
        assert!(byte_cache.get("a").is_none());
        assert!(byte_cache.get("b").is_some());
        assert!(byte_cache.get("c").is_some());
        assert_eq!(byte_cache.total_bytes(), 100);

        // 3. Oversized entry (> max_bytes) handled without panic/loop and does not exceed budget
        let oversized = byte_cache.insert("huge".into(), mk(150, 50, "huge"));
        assert_eq!(oversized.raw.len(), 150);
        assert!(byte_cache.get("huge").is_none());
        assert!(byte_cache.total_bytes() <= 100);

        // 4. clear() resets cache
        byte_cache.clear();
        assert_eq!(byte_cache.len(), 0);
        assert_eq!(byte_cache.total_bytes(), 0);

        // 5. binary_payload_response immutable Cache-Control
        let payload = mk(16, 8, "abc123");
        let resp = cache::binary_payload_response(&HeaderMap::new(), &payload, true);
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
    }

    #[tokio::test]
    async fn gzip_middleware_compresses_large_json_and_skips_small_and_glb() {
        let engine = Arc::new(BimEngine::in_memory());
        let (addr, shutdown) = spawn_test_server(ServerState::new(Arc::clone(&engine))).await;

        // 1. Small JSON response (< 1024 bytes) -> not gzipped
        let small = http_request_bytes_with_headers(
            addr,
            "GET",
            "/health",
            &[("Accept-Encoding", "gzip")],
            None,
        )
        .await;
        assert_eq!(small.status, 200);
        assert_eq!(small.headers.get("content-encoding"), None);
        let small_json: Value = serde_json::from_slice(&small.body).unwrap();
        assert_eq!(small_json["ok"], true);

        // 2. Large JSON response (>= 1024 bytes) -> gzipped, CORS preserved
        let schema_raw = http_request_bytes(addr, "GET", "/api/v1/schema").await;
        assert_eq!(schema_raw.status, 200);
        assert!(schema_raw.body.len() >= 1024);

        let schema_gz = http_request_bytes_with_headers(
            addr,
            "GET",
            "/api/v1/schema",
            &[("Accept-Encoding", "GZIP")],
            None,
        )
        .await;
        assert_eq!(schema_gz.status, 200);
        assert_eq!(
            schema_gz
                .headers
                .get("content-encoding")
                .map(String::as_str),
            Some("gzip")
        );
        assert!(schema_gz
            .headers
            .get("vary")
            .unwrap()
            .to_ascii_lowercase()
            .contains("accept-encoding"));
        assert_eq!(
            schema_gz
                .headers
                .get("access-control-allow-origin")
                .map(String::as_str),
            Some("*")
        );
        assert!(schema_gz.body.len() < schema_raw.body.len());
        assert_eq!(gunzip_to_vec(&schema_gz.body), schema_raw.body);

        // 3. GLB binary response (>= 1024 bytes, model/gltf-binary) -> NOT gzipped
        let mut glb_payload = b"glTF\x02\x00\x00\x00".to_vec();
        glb_payload.resize(4096, 0u8);
        let put_glb = http_request_bytes_with_headers(
            addr,
            "PUT",
            "/api/assets/glb",
            &[],
            Some(&glb_payload),
        )
        .await;
        assert_eq!(put_glb.status, 200);
        let put_json: Value = serde_json::from_slice(&put_glb.body).unwrap();
        let sha = put_json["sha256"].as_str().unwrap();

        let get_glb = http_request_bytes_with_headers(
            addr,
            "GET",
            &format!("/api/assets/{sha}"),
            &[("Accept-Encoding", "gzip")],
            None,
        )
        .await;
        assert_eq!(get_glb.status, 200);
        assert_eq!(
            get_glb.headers.get("content-type").map(String::as_str),
            Some("model/gltf-binary")
        );
        assert_eq!(get_glb.headers.get("content-encoding"), None);
        assert_eq!(get_glb.body, glb_payload);

        let _ = shutdown.send(());
    }
}
