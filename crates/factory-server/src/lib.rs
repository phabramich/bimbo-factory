//! Layer 3: Unified HTTP + WebSocket server combining `bimbo-server`, Factory VCS/MR APIs,
//! Studio live 3D viewer, and Factory Web UI.

pub mod demo;
pub mod error;
pub mod opening_tasks;
pub mod routes;
pub mod schedules;
pub mod state;
mod versions;

use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use bimbo_engine::MAX_ASSET_BYTES;
use bimbo_server::{build_router_with_state, ServerState};
use thiserror::Error;
use tokio::net::TcpListener;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

pub use demo::{seed_demo_repo, DemoSeedResult};
pub use error::{ApiErrorBody, FactoryApiError};
pub use state::FactoryState;

#[derive(Debug, Error)]
pub enum FactoryServerError {
    #[error("failed to bind TCP listener on {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error("server I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Debug, Default)]
pub struct FactoryServerConfig {
    pub web_dir: Option<PathBuf>,
    pub studio_dir: Option<PathBuf>,
}

async fn factory_api_not_found() -> (StatusCode, Json<ApiErrorBody>) {
    (
        StatusCode::NOT_FOUND,
        Json(ApiErrorBody {
            code: "NOT_FOUND".to_owned(),
            message: "Factory API endpoint not found".to_owned(),
            errors: Vec::new(),
            details: None,
        }),
    )
}

async fn protected_branch_write_guard(
    State(state): State<FactoryState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let method = req.method().clone();
    if matches!(method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(req).await;
    }
    let path = req.uri().path();
    // Allow read-only Design dialog queries posted via Studio
    if path.ends_with("/design") {
        return next.run(req).await;
    }
    if let Some(rest) = path.strip_prefix("/api/v1/docs/") {
        let raw_doc_id = rest.split('/').next().unwrap_or("");
        let doc_id = raw_doc_id.replace("%3A", ":").replace("%2F", "/");
        if !doc_id.is_empty() {
            if let Ok(vcs) = state.lock_vcs() {
                if let Ok(Some(branch)) = vcs.find_branch_by_workspace_doc_id(&doc_id) {
                    if branch.protected {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(ApiErrorBody {
                                code: "PROTECTED_BRANCH".to_owned(),
                                message: format!(
                                    "Ветка '{}' защищена от прямой записи. Создайте рабочую ветку.",
                                    branch.name
                                ),
                                errors: Vec::new(),
                                details: None,
                            }),
                        )
                            .into_response();
                    }
                }
            }
        }
    }
    next.run(req).await
}

pub fn build_factory_router(state: FactoryState, config: FactoryServerConfig) -> Router {
    let bimbo_state = ServerState::with_ws_hub(Arc::clone(&state.engine), state.ws_hub.clone());
    let bimbo_router = build_router_with_state(bimbo_state).layer(middleware::from_fn_with_state(
        state.clone(),
        protected_branch_write_guard,
    ));

    let api_router = Router::new()
        .route("/factory/api/v1/health", get(routes::health))
        .route("/factory/api/v1/demo/seed", post(routes::seed_demo))
        .route(
            "/factory/api/v1/repos",
            get(routes::list_repos).post(routes::create_repo),
        )
        .route("/factory/api/v1/repos/{slug}", get(routes::get_repo))
        .route(
            "/factory/api/v1/repos/{slug}/standards",
            get(routes::get_standards).put(routes::put_standards),
        )
        .route(
            "/factory/api/v1/repos/{slug}/standards/waivers",
            get(routes::list_waivers).post(routes::add_waiver),
        )
        .route(
            "/factory/api/v1/repos/{slug}/standards/waivers/{waiver_id}",
            delete(routes::delete_waiver),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches",
            get(routes::list_branches)
                .post(routes::create_branch)
                .delete(routes::delete_branch),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches/commit",
            post(routes::create_commit),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches/sync",
            post(routes::sync_branch),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches/reset",
            post(routes::reset_branch_workspace),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches/intent",
            post(routes::apply_intent_to_branch),
        )
        .route(
            "/factory/api/v1/repos/{slug}/design",
            get(routes::design_refs).post(routes::design),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches/instantiate-family",
            post(routes::instantiate_family_on_branch),
        )
        .route(
            "/factory/api/v1/repos/{slug}/artifacts",
            get(routes::list_repo_artifacts),
        )
        .route(
            "/factory/api/v1/repos/{slug}/artifacts/build",
            post(routes::build_repo_artifacts),
        )
        .route(
            "/factory/api/v1/repos/{slug}/artifacts/{artifact_id}/download",
            get(routes::download_repo_artifact),
        )
        .route(
            "/factory/api/v1/assets",
            get(routes::list_assets)
                .post(routes::upload_asset)
                .layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
        )
        .route(
            "/factory/api/v1/assets/{sha256}/download",
            get(routes::download_asset),
        )
        .route(
            "/factory/api/v1/library/families",
            get(routes::list_families).post(routes::create_family),
        )
        .route(
            "/factory/api/v1/library/families/{id}",
            get(routes::get_family),
        )
        .route(
            "/factory/api/v1/library/families/{id}/versions",
            get(versions::history).post(versions::publish),
        )
        .route(
            "/factory/api/v1/repos/{slug}/branches/update-family",
            post(versions::update),
        )
        .route(
            "/factory/api/v1/library/families/{id}/preview",
            post(routes::preview_family),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits",
            get(routes::list_commits).post(routes::create_commit),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}",
            get(routes::get_commit),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}/render-plan",
            get(routes::get_commit_render_plan),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}/export.ifc",
            get(routes::export_commit_ifc),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}/export.glb",
            get(routes::export_commit_glb),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}/quantities",
            get(routes::get_commit_quantities),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}/norms",
            get(routes::get_commit_norms),
        )
        .route(
            "/factory/api/v1/repos/{slug}/commits/{hash}/storeys/{storey_id}/svg",
            get(routes::get_commit_storey_svg),
        )
        .route("/factory/api/v1/repos/{slug}/diff", get(routes::diff_refs))
        .route(
            "/factory/api/v1/repos/{slug}/pipelines",
            get(routes::list_repo_pipelines),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs",
            get(routes::list_mrs).post(routes::create_mr),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/pipelines",
            get(routes::list_mr_pipelines),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}",
            get(routes::get_mr),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/render-plan",
            get(routes::get_mr_render_plan),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/status",
            post(routes::set_mr_status),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/check",
            post(routes::check_mr),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/threads",
            post(routes::create_mr_thread),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/threads/{thread_id}/comments",
            post(routes::add_thread_comment),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/threads/{thread_id}/resolve",
            post(routes::resolve_mr_thread),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/threads/{thread_id}/apply-fix",
            post(routes::apply_thread_fix),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/apply-all-fixes",
            post(routes::apply_all_fixes),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/merge",
            post(routes::merge_mr),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks",
            get(opening_tasks::list_opening_tasks),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks/generate",
            post(opening_tasks::generate_opening_tasks),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks/{task_id}/decision",
            post(opening_tasks::decide_opening_task),
        )
        .route(
            "/factory/api/v1/repos/{slug}/mrs/{number}/opening-tasks/apply",
            post(opening_tasks::apply_opening_tasks),
        )
        .route("/factory/api", get(factory_api_not_found))
        .route("/factory/api/{*path}", get(factory_api_not_found))
        .with_state(state);

    let mut app = api_router.merge(bimbo_router);

    if let Some(studio_dir) = config.studio_dir.filter(|p| p.exists()) {
        let studio_assets = studio_dir.join("assets");
        let studio_pres = studio_dir.join("presentation");
        app = app
            .route("/studio", get(|| async { Redirect::permanent("/studio/") }))
            .nest_service(
                "/studio/",
                ServeDir::new(&studio_dir).append_index_html_on_directories(true),
            );
        if studio_assets.exists() {
            app = app.nest_service("/assets", ServeDir::new(studio_assets));
        }
        if studio_pres.exists() {
            app = app.nest_service("/presentation", ServeDir::new(studio_pres));
        }
    }

    if let Some(web_dir) = config.web_dir.filter(|p| p.exists()) {
        let index_file = web_dir.join("index.html");
        let factory_assets = web_dir.join("factory-assets");
        if factory_assets.exists() {
            app = app.nest_service("/factory-assets", ServeDir::new(factory_assets));
        }
        app = app.fallback_service(
            ServeDir::new(&web_dir)
                .append_index_html_on_directories(true)
                .fallback(ServeFile::new(index_file)),
        );
    }

    app.layer(CorsLayer::permissive())
}

pub async fn serve_with_shutdown<F>(
    state: FactoryState,
    addr: SocketAddr,
    config: FactoryServerConfig,
    shutdown: F,
) -> Result<(), FactoryServerError>
where
    F: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|source| FactoryServerError::Bind { addr, source })?;
    let router = build_factory_router(state, config);
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::{Method, Request, StatusCode};
    use serde_json::{json, Value};
    use tower::ServiceExt;

    use super::*;

    async fn send_json(
        app: &Router,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req_builder = Request::builder().method(method).uri(uri);
        let req = match body {
            Some(val) => req_builder
                .header("content-type", "application/json")
                .body(Body::from(serde_json::to_vec(&val).unwrap()))
                .unwrap(),
            None => req_builder.body(Body::empty()).unwrap(),
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 16 * 1024 * 1024).await.unwrap();
        let val: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, val)
    }

    async fn send_raw(app: &Router, uri: &str) -> (StatusCode, Vec<u8>) {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 16 * 1024 * 1024).await.unwrap();
        (status, bytes.to_vec())
    }

    #[tokio::test]
    async fn full_demo_autofix_merge_and_exports_e2e() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());

        // 1. Seed demo
        let (st, seed) = send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(seed["repo"]["slug"], "jk-rechnoy");

        // 2. Check MR #1 initially fails Clashes & Standards
        let (st, mr1) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(mr1["latestGateRun"]["overallStatus"], "fail");
        assert!(!mr1["mergeCheck"]["canMerge"].as_bool().unwrap());
        assert_eq!(
            mr1["deltaClashes"]["newClashes"].as_array().unwrap().len(),
            1
        );

        // Check MR #2 starts completely green (all 4 gates pass!)
        let (st, mr2_init) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(mr2_init["latestGateRun"]["overallStatus"], "pass");
        assert_eq!(mr2_init["evaluationMode"], "mergedResult");
        assert!(mr2_init["mergeCheck"]["canMerge"].as_bool().unwrap());

        // Merge must be blocked while gates fail
        let (st, blocked) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/merge",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(blocked["code"], "MERGE_BLOCKED_BY_GATES");

        // 3. Apply all AI auto-fixes -> gates turn clean and merge succeeds
        let (st, fixed_mr1) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/apply-all-fixes",
            Some(json!({ "actor": "architect-anna" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_ne!(fixed_mr1["latestGateRun"]["overallStatus"], "fail");
        assert_eq!(
            fixed_mr1["deltaClashes"]["newClashes"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        assert!(fixed_mr1["mergeCheck"]["canMerge"].as_bool().unwrap());

        let (st, merged1) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/merge",
            Some(json!({ "author": "gip-sergey" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(merged1["detail"]["mr"]["status"], "merged");
        let merge_hash = merged1["mergeCommit"]["hash"].as_str().unwrap().to_owned();

        // 4. Verify live BimEngine workspace for `main` was synced (contains Storey 3)
        let main_doc = state.engine.get_snapshot("ws:jk-rechnoy:main").unwrap();
        assert!(main_doc.entities.contains_key("storey:3"));

        // 5. MR #2 must evaluate as mergedResult on top of updated main (no false Storey 3 deletions!)
        let (st, mr2_after) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(mr2_after["evaluationMode"], "mergedResult");
        assert_eq!(mr2_after["diff"]["summary"]["deleted"], 0);
        assert_eq!(mr2_after["roomChanges"].as_array().unwrap().len(), 6);
        assert!(mr2_after["roomChanges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|change| !change["before"].is_null()
                && !change["after"].is_null()
                && change["outlineChanged"] == true));
        let (st, err) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/render-plan?side=head&expectedBaseCommit=old",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "STALE_REVIEW");
        assert_eq!(mr2_after["latestGateRun"]["overallStatus"], "pass");
        assert!(mr2_after["mergeCheck"]["canMerge"].as_bool().unwrap());

        // MR #2 merged render-plan includes Storey 3 from updated main!
        let (st, mr2_plan) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/render-plan?side=head",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(mr2_plan["meshes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["storeyId"] == "storey:3"));

        let (st, merged2) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/merge",
            Some(json!({ "author": "gip-sergey" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(merged2["detail"]["mr"]["status"], "merged");
        assert_eq!(
            merged2["mergeCommit"]["treeHash"],
            mr2_after["latestGateRun"]["gates"][0]["details"]["treeHash"]
        );

        // 6. Verify IFC 4.3, GLB, SVG, and BimEngine /api/v1/docs endpoints
        let (st, ifc_bytes) = send_raw(
            &app,
            &format!("/factory/api/v1/repos/jk-rechnoy/commits/{merge_hash}/export.ifc"),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let ifc_text = String::from_utf8_lossy(&ifc_bytes);
        assert!(ifc_text.contains("ISO-10303-21"));

        let (st, glb_bytes) = send_raw(
            &app,
            &format!("/factory/api/v1/repos/jk-rechnoy/commits/{merge_hash}/export.glb"),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(glb_bytes.starts_with(b"glTF"));

        let (st, svg_bytes) = send_raw(
            &app,
            &format!("/factory/api/v1/repos/jk-rechnoy/commits/{merge_hash}/storeys/storey:3/svg"),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(String::from_utf8_lossy(&svg_bytes).contains("<svg"));

        let (st, docs) = send_json(&app, Method::GET, "/api/v1/docs", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(docs
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["id"] == "ws:jk-rechnoy:main"));
    }

    #[tokio::test]
    async fn three_way_conflict_detection_and_resolution_e2e() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());

        send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;

        // Create two branches from main that both modify space:1_living_sw name differently
        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({ "name": "feat/rename-a", "fromRef": "main" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({ "name": "feat/rename-b", "fromRef": "main" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({
                "branch": "feat/rename-a",
                "commit": true,
                "message": "rename A",
                "intent": { "type": "updateSpace", "id": "space:1_living_sw", "name": "Гостиная А" }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({
                "branch": "feat/rename-b",
                "commit": true,
                "message": "rename B",
                "intent": { "type": "updateSpace", "id": "space:1_living_sw", "name": "Гостиная Б" }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, mr_a) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            Some(json!({
                "title": "Rename A",
                "sourceBranch": "feat/rename-a",
                "targetBranch": "main"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let num_a = mr_a["mr"]["number"].as_u64().unwrap();

        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{num_a}/merge"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, mr_b) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            Some(json!({
                "title": "Rename B",
                "sourceBranch": "feat/rename-b",
                "targetBranch": "main"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(!mr_b["mergeCheck"]["canMerge"].as_bool().unwrap());
        assert_eq!(
            mr_b["mergeCheck"]["conflicts"][0]["entityId"],
            "space:1_living_sw"
        );
        let num_b = mr_b["mr"]["number"].as_u64().unwrap();

        let (st, conflict_err) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{num_b}/merge"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(conflict_err["code"], "MERGE_CONFLICTS");

        let (st, resolved_merge) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{num_b}/merge"),
            Some(json!({
                "conflictResolutions": { "space:1_living_sw": "takeTheirs" }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(resolved_merge["detail"]["mr"]["status"], "merged");
        let main_doc = state.engine.get_snapshot("ws:jk-rechnoy:main").unwrap();
        assert_eq!(main_doc.entities["space:1_living_sw"].name(), "Гостиная Б");
        let run = &resolved_merge["detail"]["latestGateRun"];
        assert_eq!(
            run["gates"][0]["details"]["evaluationMode"],
            "resolvedResult"
        );
        assert_eq!(
            run["gates"][0]["details"]["treeHash"],
            resolved_merge["mergeCommit"]["treeHash"]
        );
        let (st, _) = send_json(
            &app,
            Method::DELETE,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({"branch":"feat/rename-b"})),
        )
        .await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let url = format!("/factory/api/v1/repos/jk-rechnoy/mrs/{num_b}");
        let (st, history) = send_json(&app, Method::GET, &url, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(history["evaluationMode"], "historicalMerge");
        assert_eq!(history["diff"], resolved_merge["detail"]["diff"]);
        assert!(history["sourceWorkspaceDocId"].is_null());
        assert_eq!(
            send_raw(&app, &format!("{url}/render-plan?side=head"))
                .await
                .0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn merged_results_pipeline_catches_cross_branch_clash_e2e() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state, FactoryServerConfig::default());

        send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({ "name": "feat/new-column", "fromRef": "main" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({ "name": "feat/new-duct", "fromRef": "main" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);

        // Branch A adds column at [10.0, 6.0] on Storey 2 and merges cleanly.
        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({
                "branch": "feat/new-column",
                "commit": true,
                "message": "add column on level 2",
                "intent": {
                    "type": "createColumn",
                    "id": "col:cross_2",
                    "storeyId": "storey:2",
                    "typeId": "prof:col_400",
                    "name": "Колонна К-2.Cross",
                    "base": [10.0, 6.0],
                    "span": { "mode": "fixed", "height": 2.75 }
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, mr_col) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            Some(json!({
                "title": "Add column K-2.Cross",
                "sourceBranch": "feat/new-column",
                "targetBranch": "main"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(mr_col["latestGateRun"]["overallStatus"], "pass");
        let col_num = mr_col["mr"]["number"].as_u64().unwrap();

        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{col_num}/merge"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Branch B (from Commit 1, before column existed) routes duct through [10.0, 6.0, 4.6].
        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({
                "branch": "feat/new-duct",
                "commit": true,
                "message": "route duct on level 2",
                "intent": {
                    "type": "batch",
                    "items": [
                        {
                            "intent": {
                                "type": "updateMepNode",
                                "id": "mnode:1_riser",
                                "kind": "elbow"
                            }
                        },
                        {
                            "intent": {
                                "type": "createMepNode",
                                "id": "mnode:2_riser",
                                "systemId": "sys:hvac",
                                "name": "Стояк Э2",
                                "position": [14.5, 6.0, 4.6],
                                "kind": "elbow",
                                "storeyId": "storey:2"
                            }
                        },
                        {
                            "intent": {
                                "type": "createMepNode",
                                "id": "mnode:2_cross_end",
                                "systemId": "sys:hvac",
                                "name": "Ветка Э2 конец",
                                "position": [7.0, 6.0, 4.6],
                                "kind": "cap",
                                "storeyId": "storey:2"
                            }
                        },
                        {
                            "intent": {
                                "type": "createMepSegment",
                                "id": "mseg:2_riser",
                                "systemId": "sys:hvac",
                                "name": "Стояк Э2",
                                "kind": "duct",
                                "typeId": "prof:duct",
                                "startNodeId": "mnode:1_riser",
                                "endNodeId": "mnode:2_riser"
                            }
                        },
                        {
                            "intent": {
                                "type": "createMepSegment",
                                "id": "mseg:2_cross",
                                "systemId": "sys:hvac",
                                "name": "Ветка Э2",
                                "kind": "duct",
                                "typeId": "prof:duct",
                                "startNodeId": "mnode:2_riser",
                                "endNodeId": "mnode:2_cross_end"
                            }
                        }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Open MR for Branch B -> Merged Results pipeline MUST catch the cross-branch clash!
        let (st, mr_duct) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            Some(json!({
                "title": "Route duct on level 2",
                "sourceBranch": "feat/new-duct",
                "targetBranch": "main"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(mr_duct["evaluationMode"], "mergedResult");
        assert_eq!(mr_duct["latestGateRun"]["overallStatus"], "fail");
        assert!(!mr_duct["deltaClashes"]["newClashes"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(!mr_duct["mergeCheck"]["canMerge"].as_bool().unwrap());

        let duct_num = mr_duct["mr"]["number"].as_u64().unwrap();
        let (st, merge_err) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{duct_num}/merge"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(merge_err["code"], "MERGE_BLOCKED_BY_GATES");

        // The duct branch adds the same column ID away from the duct.
        // Its own model is clean, but choosing the target column intersects
        // the new route. Both choices have the same pair of commit hashes.
        let (st, _) = send_json(&app, Method::POST, "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({"branch":"feat/new-duct","commit":true,"intent":{
                "type":"createColumn","id":"col:cross_2","storeyId":"storey:2","typeId":"prof:col_400",
                "name":"New position","base":[4.0,2.0],"span":{"mode":"fixed","height":2.75}
            }}))).await;
        assert_eq!(st, StatusCode::OK);
        let mr_url = format!("/factory/api/v1/repos/jk-rechnoy/mrs/{duct_num}");
        let (_, conflicted) = send_json(&app, Method::GET, &mr_url, None).await;
        assert_eq!(conflicted["evaluationMode"], "conflictFallback");
        assert!(conflicted["deltaClashes"]["newClashes"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(conflicted["latestGateRun"]["overallStatus"], "fail");
        let (st, blocked) = send_json(
            &app,
            Method::POST,
            &format!("{mr_url}/merge"),
            Some(json!({"conflictResolutions":{"col:cross_2":"takeOurs"}})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(blocked["code"], "MERGE_BLOCKED_BY_GATES");
        let (st, fixed) = send_json(
            &app,
            Method::POST,
            &format!("{mr_url}/merge"),
            Some(json!({"conflictResolutions":{"col:cross_2":"takeTheirs"}})),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{fixed}");
        assert_eq!(
            fixed["detail"]["latestGateRun"]["gates"][0]["details"]["treeHash"],
            fixed["mergeCommit"]["treeHash"]
        );
    }

    #[tokio::test]
    async fn protected_draft_fork_revision_guard_and_history_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let state = FactoryState::open(dir.path()).unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());
        send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;
        let base = "/factory/api/v1/repos/jk-rechnoy";
        let mr = format!("{base}/mrs/2");
        let branches = format!("{base}/branches");
        let (_, initial) = send_json(&app, Method::GET, &mr, None).await;
        let (st, stale) = send_json(
            &app,
            Method::POST,
            &format!("{mr}/merge"),
            Some(json!({"expectedHeadCommit":"outdated"})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(stale["code"], "STALE_REVIEW");
        let (st, edited) = send_json(&app, Method::POST, &format!("{branches}/intent"), Some(json!({
            "branch":"main", "intent":{"type":"updateSpace","id":"space:1_living_sw","name":"Рабочий вариант"}
        }))).await;
        assert_eq!(st, StatusCode::OK);
        let rev = edited["revision"].as_u64().unwrap();
        let (_, review) = send_json(&app, Method::GET, &mr, None).await;
        assert_eq!(review["targetDirty"]["liveRevision"], rev);
        assert_eq!(review["mergeCheck"]["canMerge"], false);
        let (st, blocked) = send_json(&app, Method::POST, &format!("{mr}/merge"), None).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(blocked["code"], "WORKSPACE_DIRTY");
        let fork = "ar/recovery";
        let (st, copied) = send_json(
            &app,
            Method::POST,
            &branches,
            Some(json!({"name":fork,"fromRef":"main","fromWorkspaceRevision":rev})),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{copied}");
        assert_eq!(copied["dirty"]["isDirty"], true);
        assert_eq!(copied["headCommit"], initial["mr"]["baseCommit"]);
        let (st, deleted) = send_json(
            &app,
            Method::DELETE,
            &branches,
            Some(json!({"branch":fork})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(deleted["code"], "WORKSPACE_DIRTY");
        let reset = format!("{branches}/reset");
        let (st, err) = send_json(
            &app,
            Method::POST,
            &reset,
            Some(json!({"branch":"main","expectedRevision":rev-1})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "REVISION_CONFLICT");
        assert_eq!(
            state
                .engine
                .get_snapshot("ws:jk-rechnoy:main")
                .unwrap()
                .entities["space:1_living_sw"]
                .name(),
            "Рабочий вариант"
        );
        assert_eq!(
            send_json(
                &app,
                Method::POST,
                &reset,
                Some(json!({"branch":"main","expectedRevision":rev}))
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            send_json(&app, Method::POST, &format!("{mr}/merge"), None)
                .await
                .0,
            StatusCode::OK
        );
        drop(app);
        drop(state);
        let state = FactoryState::open(dir.path()).unwrap();
        let recovered = state
            .engine
            .get_snapshot(copied["workspaceDocId"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            recovered.entities["space:1_living_sw"].name(),
            "Рабочий вариант"
        );
        let app = build_factory_router(state, FactoryServerConfig::default());
        let (_, history) = send_json(&app, Method::GET, &mr, None).await;
        assert_eq!(history["mr"]["status"], "merged");
    }

    #[tokio::test]
    async fn dirty_workspace_human_blocker_and_mr_lifecycle_e2e() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state, FactoryServerConfig::default());

        send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;

        // 1. Dirty workspace blocks apply-all-fixes on MR #1 unless reset.
        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({
                "branch": "feat/level3-and-mep",
                "commit": false,
                "intent": { "type": "updateSpace", "id": "space:3_living", "name": "Черновик гостиной" }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, mr1_dirty) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(mr1_dirty["sourceDirty"]["isDirty"].as_bool().unwrap());

        let (st, dirty_err) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/apply-all-fixes",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(dirty_err["code"], "WORKSPACE_DIRTY");

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/reset",
            Some(json!({ "branch": "feat/level3-and-mep" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, fixed) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/apply-all-fixes",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(fixed["mergeCheck"]["canMerge"].as_bool().unwrap());

        // 2. Duplicate open MR is rejected.
        let (st, dup_err) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            Some(json!({
                "title": "Duplicate",
                "sourceBranch": "opt/spacious-apartments",
                "targetBranch": "main"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(dup_err["code"], "ALREADY_EXISTS");

        // 3. Human Blocker thread blocks MR #2 even when all CI gates are pass!
        let (st, blocker_thread) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/threads",
            Some(json!({
                "title": "Стоп от ГИПа",
                "body": "Уточнить инсоляцию гостиной",
                "author": "gip-sergey",
                "severity": "blocker"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let tid = blocker_thread["id"].as_str().unwrap().to_owned();

        let (st, block_err) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/merge",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(block_err["code"], "MERGE_BLOCKED_BY_THREADS");

        // Resolve blocker -> MR #2 becomes mergeable again.
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/2/threads/{tid}/resolve"),
            Some(json!({ "resolved": true })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        // Close & reopen MR #2, then close & delete branch feat/level3-and-mep via DELETE /branches.
        let (st, closed) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/status",
            Some(json!({ "status": "closed" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(closed["mr"]["status"], "closed");

        let (st, reopened) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/status",
            Some(json!({ "status": "open" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(reopened["mr"]["status"], "open");
        assert!(reopened["mergeCheck"]["canMerge"].as_bool().unwrap());

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/status",
            Some(json!({ "status": "closed" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, _) = send_json(
            &app,
            Method::DELETE,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({ "branch": "feat/level3-and-mep" })),
        )
        .await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let url = "/factory/api/v1/repos/jk-rechnoy/mrs/1";
        let (st, history) = send_json(&app, Method::GET, url, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(history["evaluationMode"], "closedSnapshot");
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("{url}/status"),
            Some(json!({"status":"open"})),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        assert_eq!(
            send_json(&app, Method::GET, url, None).await.1["mr"]["status"],
            "closed"
        );
    }

    #[tokio::test]
    async fn pipelines_history_endpoints_e2e() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state, FactoryServerConfig::default());

        let (st, _) = send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;
        assert_eq!(st, StatusCode::OK);

        // Repo detail reports pipelineCount & mainMetrics
        let (st, repo_detail) =
            send_json(&app, Method::GET, "/factory/api/v1/repos/jk-rechnoy", None).await;
        assert_eq!(st, StatusCode::OK);
        assert!(repo_detail["pipelineCount"].as_u64().unwrap() >= 2);
        assert!(repo_detail["totalCommitCount"].as_u64().unwrap() >= 1);
        assert!(
            repo_detail["mainMetrics"]["grossFloorAreaM2"]
                .as_f64()
                .unwrap()
                > 0.0
        );

        // MR list includes latestGates stage summaries
        let (st, mrs) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(mrs.as_array().unwrap().len(), 2);
        assert_eq!(mrs[0]["latestGates"].as_array().unwrap().len(), 5);

        // Repo pipelines returns >= 2 runs across MR !1 (fail) & MR !2 (pass)
        let (st, repo_pipes) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/pipelines",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let runs = repo_pipes.as_array().unwrap();
        assert!(runs.len() >= 2);
        assert!(runs.iter().any(|r| r["mrNumber"] == 1
            && r["overallStatus"] == "fail"
            && r["gates"].as_array().unwrap().len() == 5));
        assert!(runs.iter().any(|r| r["mrNumber"] == 2
            && r["overallStatus"] == "pass"
            && r["gates"].as_array().unwrap().len() == 5));

        // Apply all fixes on MR !1 -> MR pipelines now contains newest != fail and previous == fail
        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/apply-all-fixes",
            Some(json!({ "actor": "architect-anna" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);

        let (st, mr1_pipes) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/pipelines",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let mr1_runs = mr1_pipes.as_array().unwrap();
        assert!(mr1_runs.len() >= 2);
        assert_ne!(mr1_runs[0]["overallStatus"], "fail");
        assert_eq!(mr1_runs[1]["overallStatus"], "fail");
    }

    #[tokio::test]
    async fn review_package_survives_reopen_and_restores_the_same_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = "/factory/api/v1/repos/jk-rechnoy";
        let app = build_factory_router(
            FactoryState::open(dir.path()).unwrap(),
            FactoryServerConfig::default(),
        );
        assert_eq!(
            send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None)
                .await
                .0,
            StatusCode::OK
        );
        let (_, detail) = send_json(&app, Method::GET, &format!("{root}/mrs/2"), None).await;
        let mut query = json!({"mr":2,"expectedBaseCommit":detail["mr"]["baseCommit"],
            "expectedHeadCommit":detail["mr"]["headCommit"],"expectedMode":detail["evaluationMode"],
            "query":{"action":"compare","from":"storey:1","to":"storey:1","layer":"spaces"}});
        let (st, plans) = send_json(
            &app,
            Method::POST,
            &format!("{root}/design"),
            Some(query.clone()),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{plans}");
        assert!(plans["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["status"] == "geometry"));
        query["expectedHeadCommit"] = json!("stale");
        assert_eq!(
            send_json(&app, Method::POST, &format!("{root}/design"), Some(query))
                .await
                .0,
            StatusCode::CONFLICT
        );
        let room = detail["roomChanges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "space:1_bedroom_se")
            .unwrap();
        assert_eq!(room["before"]["areaM2"], 33.75);
        assert_eq!(room["after"]["areaM2"], 23.5);
        assert_eq!(room["before"]["ifcGlobalId"], room["after"]["ifcGlobalId"]);
        let guid = room["after"]["ifcGlobalId"].as_str().unwrap();
        let run = detail["latestGateRun"]["id"].as_str().unwrap();
        let (_, current) =
            send_json(&app, Method::POST, &format!("{root}/mrs/2/check"), None).await;
        assert_ne!(current["latestGateRun"]["id"], run);
        drop(app);
        let app = build_factory_router(
            FactoryState::open(dir.path()).unwrap(),
            FactoryServerConfig::default(),
        );
        let (_, entries) = send_json(
            &app,
            Method::GET,
            &format!("{root}/artifacts?mrNumber=2&gateRunId={run}"),
            None,
        )
        .await;
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 11);
        assert!(entries.iter().all(|item| item["gateRunId"] == run));
        let id = entries.iter().find(|a| a["kind"] == "manifest").unwrap()["id"]
            .as_str()
            .unwrap();
        let (_, manifest) = send_json(
            &app,
            Method::GET,
            &format!("{root}/artifacts/{id}/download"),
            None,
        )
        .await;
        assert_eq!(manifest["evaluationMode"], "mergedResult");
        assert_eq!(manifest["gateRunId"], run);
        assert_eq!(
            manifest["treeHash"],
            detail["latestGateRun"]["gates"][0]["details"]["treeHash"]
        );
        let files = manifest["files"].as_array().unwrap();
        assert_eq!(files.len() + 1, entries.len());
        let mut model = None;
        for file in files {
            let id = file["id"].as_str().unwrap();
            let (st, data) = send_raw(&app, &format!("{root}/artifacts/{id}/download")).await;
            assert_eq!(st, StatusCode::OK);
            assert_eq!(file["sha256"], bimbo_engine::sha256_hex(&data));
            assert_eq!(file["sizeBytes"], data.len());
            match file["kind"].as_str().unwrap() {
                "model" => model = Some(serde_json::from_slice::<Value>(&data).unwrap()),
                "scheduleCsv" => {
                    let text = std::str::from_utf8(&data).unwrap();
                    assert!(text.contains("\"materials\""));
                    assert!(text.contains("\"spaces\""));
                }
                "roomsCsv" => {
                    let text = std::str::from_utf8(&data).unwrap();
                    assert!(text.starts_with('\u{feff}'));
                    assert_eq!(text.lines().count(), 11);
                    assert!(text
                        .lines()
                        .any(|line| line.contains(guid) && line.contains(";23,500000;")));
                }
                "ifc43" => assert!(String::from_utf8_lossy(&data).contains(guid)),
                _ => {}
            }
        }
        let (st, restored) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos",
            Some(json!({"slug":"roundtrip","name":"Рабочая копия","model":model.unwrap()})),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(restored["commit"]["treeHash"], manifest["treeHash"]);
        let (_, issued) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/roundtrip/artifacts?kind=manifest",
            None,
        )
        .await;
        assert_eq!(issued.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn artifacts_assets_and_parametric_family_e2e() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());

        let (st, _) = send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;
        assert_eq!(st, StatusCode::OK);

        // 1. Persisted build artifacts exist for main & MRs
        let (st, artifacts) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/artifacts",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let art_arr = artifacts.as_array().unwrap();
        assert!(art_arr.len() >= 6);
        assert!(art_arr.iter().any(|a| a["kind"] == "ifc43"));
        assert!(art_arr.iter().any(|a| a["kind"] == "glb"));
        assert!(art_arr.iter().any(|a| a["kind"] == "quantities"));
        assert!(art_arr.iter().any(|a| a["kind"] == "storeySvg"));

        let ifc_id = art_arr.iter().find(|a| a["kind"] == "ifc43").unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (st, ifc_bytes) = send_raw(
            &app,
            &format!("/factory/api/v1/repos/jk-rechnoy/artifacts/{ifc_id}/download"),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(String::from_utf8_lossy(&ifc_bytes).contains("ISO-10303-21"));

        // 2. Global Asset Store has >= 2 GLB assets served by both Factory and bimbo-server
        let (st, assets) = send_json(&app, Method::GET, "/factory/api/v1/assets", None).await;
        assert_eq!(st, StatusCode::OK);
        let asset_arr = assets.as_array().unwrap();
        assert!(asset_arr.len() >= 2);
        let glb_sha = asset_arr[0]["sha256"].as_str().unwrap().to_owned();

        let (st, err) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/library/families",
            Some(json!({
                "slug":"param-kitchen-module", "name":"Duplicate", "category":"casework",
                "assetSha256":glb_sha, "bboxMin":[0,0,0], "bboxMax":[1,1,1]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "ALREADY_EXISTS");

        let (st, asset_dl) =
            send_raw(&app, &format!("/factory/api/v1/assets/{glb_sha}/download")).await;
        assert_eq!(st, StatusCode::OK);
        assert!(asset_dl.starts_with(b"glTF"));

        let (st, bimbo_asset_dl) = send_raw(&app, &format!("/api/v1/assets/{glb_sha}")).await;
        assert_eq!(st, StatusCode::OK);
        assert!(bimbo_asset_dl.starts_with(b"glTF"));

        // 3. Family library lists static AHU + parametric kitchen
        let (st, fams) =
            send_json(&app, Method::GET, "/factory/api/v1/library/families", None).await;
        assert_eq!(st, StatusCode::OK);
        let fam_arr = fams.as_array().unwrap();
        assert_eq!(fam_arr.len(), 2);
        assert!(fam_arr.iter().any(|f| f["kind"] == "static"));
        assert!(fam_arr.iter().any(|f| f["kind"] == "parametric"));

        // 4. Parametric preview with custom parameters
        let (st, preview) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/library/families/fam:param-kitchen-module/preview",
            Some(json!({
                "params": {
                    "widthM": 3.6,
                    "sections": 6,
                    "includeUpperCabinets": false
                }
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let bbox_w = preview["evaluated"]["bbox"]["max"][0].as_f64().unwrap()
            - preview["evaluated"]["bbox"]["min"][0].as_f64().unwrap();
        assert!((bbox_w - 3.6).abs() < 1e-6);
        assert!(preview["intentBatch"]["items"].as_array().unwrap().len() >= 2);

        // 5. Instantiate parametric kitchen into opt/spacious-apartments and commit
        let (st, inst_res) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/instantiate-family",
            Some(json!({
                "branch": "opt/spacious-apartments",
                "familyId": "fam:param-kitchen-module",
                "params": { "widthM": 3.0, "sections": 5, "includeUpperCabinets": true },
                "storeyId": "storey:1",
                "position": [6.0, 2.0, 0.0],
                "rotationDeg": 0.0,
                "name": "Кухня КВ-101",
                "actor": "architect-anna",
                "commit": true
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let ftype_id = inst_res["familyTypeId"].as_str().unwrap().to_owned();
        let inst_id = inst_res["instanceId"].as_str().unwrap().to_owned();
        let new_commit_hash = inst_res["commit"]["hash"].as_str().unwrap().to_owned();

        let ws_doc = state
            .engine
            .get_snapshot("ws:jk-rechnoy:opt__spacious-apartments")
            .unwrap();
        assert!(ws_doc.entities.contains_key(&ftype_id));
        assert!(ws_doc.entities.contains_key(&inst_id));

        let base = "/factory/api/v1/library/families/fam:param-kitchen-module";
        let release = json!({"expectedVersion":"2.0.0","version":"2.1.0","name":"Кухня 3200","description":"Новые размеры","params":{"widthM":3.2}});
        let (st, latest) = send_json(
            &app,
            Method::POST,
            &format!("{base}/versions"),
            Some(release.clone()),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{latest}");
        assert_eq!(
            send_json(
                &app,
                Method::POST,
                &format!("{base}/versions"),
                Some(release)
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
        let (_, old) = send_json(
            &app,
            Method::POST,
            &format!("{base}/preview"),
            Some(json!({"version":"2.0.0"})),
        )
        .await;
        assert_eq!(old["evaluated"]["metrics"]["widthM"], 2.4);
        let (_, new) = send_json(
            &app,
            Method::POST,
            &format!("{base}/preview"),
            Some(json!({"version":"2.1.0"})),
        )
        .await;
        assert_eq!(new["evaluated"]["metrics"]["widthM"], 3.2);
        assert_ne!(new["family"]["assetSha256"], old["family"]["assetSha256"]);
        let route = "/factory/api/v1/repos/jk-rechnoy/branches/update-family";
        let mut query = json!({"branch":"opt/spacious-apartments","familyId":"fam:param-kitchen-module","version":"2.1.0","fromType":ftype_id});
        let (st, plan) = send_json(&app, Method::POST, route, Some(query.clone())).await;
        assert_eq!(st, StatusCode::OK, "{plan}");
        assert_eq!(plan["instances"][0]["id"], inst_id);
        assert_eq!(
            state
                .engine
                .get_snapshot("ws:jk-rechnoy:opt__spacious-apartments")
                .unwrap(),
            ws_doc
        );
        query["applyToken"] = plan["token"].clone();
        let mut wrong = query.clone();
        wrong["params"] = json!({"widthM":2.2});
        assert_eq!(
            send_json(&app, Method::POST, route, Some(wrong)).await.0,
            StatusCode::CONFLICT
        );
        let (st, updated) = send_json(&app, Method::POST, route, Some(query.clone())).await;
        assert_eq!(st, StatusCode::OK, "{updated}");
        assert_eq!(updated["appliedRevision"], ws_doc.revision + 1);
        assert_eq!(
            send_json(&app, Method::POST, route, Some(query)).await.0,
            StatusCode::CONFLICT
        );
        let updated = state
            .engine
            .get_snapshot("ws:jk-rechnoy:opt__spacious-apartments")
            .unwrap();
        assert_eq!(updated.entities[&ftype_id], ws_doc.entities[&ftype_id]);
        let current = json!(updated.entities[&inst_id]);
        assert_eq!(current["typeId"], new["evaluated"]["typeId"]);
        assert_eq!(
            current["placement"],
            json!(ws_doc.entities[&inst_id])["placement"]
        );
        assert_eq!(
            current["externalRef"]["sourceId"],
            "fam:param-kitchen-module@2.1.0"
        );

        let (st, commit_ifc) = send_raw(
            &app,
            &format!("/factory/api/v1/repos/jk-rechnoy/commits/{new_commit_hash}/export.ifc"),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert!(String::from_utf8_lossy(&commit_ifc).contains("IFCFURNITURE"));

        // 6. On-demand build artifacts on updated branch
        let (st, built) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/artifacts/build",
            Some(json!({ "ref": "opt/spacious-apartments", "actor": "architect-anna" })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(built.as_array().unwrap().len() >= 4);
    }

    #[tokio::test]
    async fn protected_guard_branch_sync_waivers_and_opening_tasks_e2e() {
        let state = FactoryState::in_memory().unwrap();
        seed_demo_repo(&state, false).unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());

        // 1. Protected branch middleware blocks direct mutations on main Studio doc, allows GET & POST /design
        let (st_get, _) = send_raw(&app, "/api/v1/docs/ws:jk-rechnoy:main/summary").await;
        assert_eq!(st_get, StatusCode::OK);
        let (st_des, _) = send_json(
            &app,
            Method::POST,
            "/api/v1/docs/ws:jk-rechnoy:main/design",
            Some(json!({"action":"levels"})),
        )
        .await;
        assert_eq!(st_des, StatusCode::OK);
        let (st_mut, err_body) = send_json(
            &app,
            Method::POST,
            "/api/v1/docs/ws:jk-rechnoy:main/commit",
            Some(json!({"baseRevision":1,"intent":{"type":"createStorey","buildingId":"bldg:1","name":"Illegal","height":3.0}})),
        )
        .await;
        assert_eq!(st_mut, StatusCode::FORBIDDEN);
        assert_eq!(err_body["code"], "PROTECTED_BRANCH");

        // 2. Norms endpoint + Waiver endpoints
        let (st_n, norms_json) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/commits/main/norms",
            None,
        )
        .await;
        assert_eq!(st_n, StatusCode::OK);
        assert!(norms_json["insolation"]["windows"].is_array());

        // Drafting SVG endpoint
        let (st_svg, svg_bytes) = send_raw(
            &app,
            "/factory/api/v1/repos/jk-rechnoy/commits/main/storeys/storey:1/svg?style=drafting",
        )
        .await;
        assert_eq!(st_svg, StatusCode::OK);
        assert!(String::from_utf8_lossy(&svg_bytes).contains("hatch-struct"));

        // Add & delete waiver
        let (st_w, waivers) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/standards/waivers",
            Some(json!({
                "ruleCode": "NORM_KEO",
                "entityId": "space:3_living",
                "reason": "Доп. освещение",
                "approvedBy": "gip"
            })),
        )
        .await;
        assert_eq!(st_w, StatusCode::CREATED);
        let wid = waivers[0]["id"].as_str().unwrap().to_owned();
        let (st_dw, waivers_after) = send_json(
            &app,
            Method::DELETE,
            &format!("/factory/api/v1/repos/jk-rechnoy/standards/waivers/{wid}"),
            None,
        )
        .await;
        assert_eq!(st_dw, StatusCode::OK);
        assert!(waivers_after.as_array().unwrap().is_empty());

        // 3. Branch sync + Opening tasks generate -> approve -> apply on a wall×pipe branch
        let (st_br, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches",
            Some(json!({ "name": "feat/pipe-wall-opening", "from": "main" })),
        )
        .await;
        assert_eq!(st_br, StatusCode::CREATED);

        // Add a pipe crossing main wall on y=0 at x=3, z=1.5
        let (st_i, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/intent",
            Some(json!({
                "branch": "feat/pipe-wall-opening",
                "commit": true,
                "message": "feat: труба через наружную стену",
                "intent": {
                    "type": "batch",
                    "items": [
                        { "as": "$n1", "intent": { "type": "createMepNode", "systemId": "sys:hvac", "name": "N1", "position": [1.0, -1.0, 1.5], "kind": "freeEnd", "storeyId": "storey:1" } },
                        { "as": "$n2", "intent": { "type": "createMepNode", "systemId": "sys:hvac", "name": "N2", "position": [1.0, 1.0, 1.5], "kind": "freeEnd", "storeyId": "storey:1" } },
                        { "intent": { "type": "createMepSegment", "systemId": "sys:hvac", "name": "PipeX", "kind": "duct", "typeId": "prof:duct", "startNodeId": "$n1", "endNodeId": "$n2" } }
                    ]
                }
            })),
        )
        .await;
        assert_eq!(st_i, StatusCode::OK);

        let (st_mr, mr_created) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs",
            Some(json!({
                "title": "Проход трубы",
                "description": "",
                "sourceBranch": "feat/pipe-wall-opening",
                "targetBranch": "main"
            })),
        )
        .await;
        assert_eq!(st_mr, StatusCode::CREATED);
        let mr_num = mr_created["mr"]["number"].as_u64().unwrap();

        let (st_gen, tasks) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{mr_num}/opening-tasks/generate"),
            Some(json!({ "marginM": 0.05 })),
        )
        .await;
        assert_eq!(st_gen, StatusCode::OK);
        let task_arr = tasks.as_array().unwrap();
        assert!(!task_arr.is_empty(), "expected MEP×Wall opening task");
        let task_id = task_arr[0]["id"].as_str().unwrap().to_owned();

        let (st_dec, decided) = send_json(
            &app,
            Method::POST,
            &format!(
                "/factory/api/v1/repos/jk-rechnoy/mrs/{mr_num}/opening-tasks/{task_id}/decision"
            ),
            Some(json!({ "status": "approved", "decidedBy": "konstr", "comment": "Ок" })),
        )
        .await;
        assert_eq!(st_dec, StatusCode::OK);
        assert_eq!(decided["status"], "approved");

        let (st_app, applied) = send_json(
            &app,
            Method::POST,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{mr_num}/opening-tasks/apply"),
            Some(json!({ "actor": "konstr", "commit": true })),
        )
        .await;
        assert_eq!(st_app, StatusCode::OK);
        assert!(applied["appliedCount"].as_u64().unwrap() >= 1);
        assert_eq!(applied["tasks"][0]["status"], "applied");

        // Sync branch from main (upToDate right now)
        let (st_sync, sync_res) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/branches/sync",
            Some(json!({ "branch": "feat/pipe-wall-opening" })),
        )
        .await;
        assert_eq!(st_sync, StatusCode::OK);
        assert_eq!(sync_res["status"], "upToDate");
    }
}
