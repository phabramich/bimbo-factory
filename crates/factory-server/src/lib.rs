//! Layer 3: Unified HTTP + WebSocket server combining `bimbo-server`, Factory VCS/MR APIs,
//! Studio live 3D viewer, and Factory Web UI.

pub mod cache;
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
use axum::response::{Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use bimbo_engine::MAX_ASSET_BYTES;
use bimbo_server::{build_router_with_state, ServerState};
use thiserror::Error;
use tokio::net::TcpListener;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

pub use cache::{CachedReviewSnapshot, ReviewSnapshotCache, ReviewSnapshotKey};
pub use demo::{seed_demo_repo, seed_plumbing_demo, DemoSeedResult};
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

// Use the same decoded route parameters as the document handlers. Read-only
// POSTs are used by Studio to populate the tree and compare revisions.
async fn workspace_policy(
    State(state): State<FactoryState>,
    axum::extract::Path(params): axum::extract::Path<std::collections::BTreeMap<String, String>>,
    mut req: Request<Body>,
    next: Next,
) -> Result<Response, FactoryApiError> {
    let path = req.uri().path();
    let wants_config = path.ends_with("/design") || path.ends_with("/norms");
    let read = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        || (req.method() == Method::POST
            && ["/design", "/plan", "/query"]
                .iter()
                .any(|suffix| path.ends_with(suffix)));
    if let Some(doc_id) = params.get("doc_id").filter(|_| wants_config || !read) {
        let vcs = state.lock_vcs()?;
        if let Some(branch) = vcs.find_branch_by_workspace_doc_id(doc_id)? {
            if branch.protected && !read {
                return Err(factory_vcs::VcsError::ProtectedBranch(format!(
                    "Ветка '{}' защищена от прямой записи. Создайте рабочую ветку.",
                    branch.name
                ))
                .into());
            }
            if wants_config {
                req.extensions_mut()
                    .insert(vcs.get_standards(&branch.repo_id)?.norms.config);
            }
        }
    }
    Ok(next.run(req).await)
}

pub fn build_factory_router(state: FactoryState, config: FactoryServerConfig) -> Router {
    let bimbo_state = ServerState::with_ws_hub(Arc::clone(&state.engine), state.ws_hub.clone());
    let bimbo_router = build_router_with_state(bimbo_state).layer(middleware::from_fn_with_state(
        state.clone(),
        workspace_policy,
    ));

    let api_router = Router::new()
        .route("/factory/api/v1/health", get(routes::health))
        .route("/factory/api/v1/demo/seed", post(routes::seed_demo))
        .route(
            "/factory/api/v1/repos",
            get(routes::list_repos)
                .post(routes::create_repo)
                .layer(DefaultBodyLimit::max(MAX_ASSET_BYTES)),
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
            "/factory/api/v1/repos/{slug}/mrs/{number}/storeys/{storey_id}/svg",
            get(routes::get_mr_storey_svg),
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

    app.layer(middleware::from_fn(
        bimbo_server::compression::gzip_response_middleware,
    ))
    .layer(CorsLayer::permissive())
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
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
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

        // The demo lacks egress data. The warning is visible and non-blocking.
        let (st, mr2_init) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(mr2_init["latestGateRun"]["overallStatus"], "warn");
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
        assert_eq!(mr2_after["latestGateRun"]["overallStatus"], "warn");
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
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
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
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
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
        assert_eq!(mr_col["latestGateRun"]["overallStatus"], "warn");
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
        assert_eq!(st, StatusCode::FORBIDDEN);
        assert_eq!(edited["code"], "PROTECTED_BRANCH");
        // Preserve the recovery path for drafts created before protection.
        let doc = "ws:jk-rechnoy:main";
        let snapshot = state.engine.get_snapshot(doc).unwrap();
        let intent = serde_json::from_value(
            json!({"type":"updateSpace","id":"space:1_living_sw","name":"Рабочий вариант"}),
        )
        .unwrap();
        let compiled = bimbo_intents::compile_intent(
            &snapshot,
            &intent,
            "legacy",
            &mut bimbo_intents::UuidIdGenerator::new(),
        )
        .unwrap();
        let rev =
            routes::commit_compiled_to_workspace(&state, doc, &compiled, "legacy", None).unwrap();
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
    async fn manual_review_previews_then_commits_the_same_draft_without_a_pipeline() {
        let app = build_factory_router(
            FactoryState::in_memory().unwrap(),
            FactoryServerConfig::default(),
        );
        send_json(&app, Method::POST, "/factory/api/v1/demo/seed", None).await;
        let repo = "/factory/api/v1/repos/jk-rechnoy";
        let (_, branch) = send_json(
            &app,
            Method::POST,
            &format!("{repo}/branches"),
            Some(json!({"name":"manual"})),
        )
        .await;
        let (st, created) = send_json(
            &app,
            Method::POST,
            &format!("{repo}/mrs"),
            Some(json!({"sourceBranch":"manual","title":"Review from Studio"})),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        assert!(created["latestGateRun"].is_null());
        let mr = format!("{repo}/mrs/{}", created["mr"]["number"]);
        assert_eq!(created["mergeCheck"]["canMerge"], false);
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("{repo}/branches/intent"),
            Some(json!({"branch":"manual","commit":false,
                "intent":{"type":"updateSpace","id":"space:1_living_sw","name":"Черновик"}})),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, preview) = send_json(
            &app,
            Method::GET,
            &format!("{mr}?preview=true&compact=true"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(preview["diff"]["summary"]["modified"], 1);
        assert_eq!(preview["mergeCheck"]["canMerge"], false);
        let rev = preview["draftRevision"].as_u64().unwrap();
        let plan = format!("{mr}/render-plan?side=head&binary=true&expectedDraftRevision={rev}");
        let (st, bytes) = send_raw(&app, &plan).await;
        assert_eq!(st, StatusCode::OK);
        assert!(bytes.starts_with(b"BMBP"));
        let save = format!("{repo}/branches/commit");
        let commit = json!({"branch":"manual","message":"Studio","expectedHeadCommit":branch["headCommit"],
            "expectedRevision":rev});
        let (st, saved) = send_json(&app, Method::POST, &save, Some(commit.clone())).await;
        assert_eq!(st, StatusCode::CREATED);
        assert_eq!(
            send_json(&app, Method::POST, &save, Some(commit)).await.0,
            StatusCode::CONFLICT
        );
        assert_eq!(send_raw(&app, &plan).await.0, StatusCode::CONFLICT);
        let (_, detail) = send_json(&app, Method::GET, &mr, None).await;
        assert_eq!(detail["mr"]["headCommit"], saved["hash"]);
        assert_eq!(detail["diff"]["summary"], preview["diff"]["summary"]);
        assert_eq!(detail["sourceDirty"]["isDirty"], false);
        assert_eq!(detail["mergeCheck"]["canMerge"], true);
        let (st, merged) = send_json(&app, Method::POST, &format!("{mr}/merge"), None).await;
        assert_eq!(st, StatusCode::OK, "{merged}");
        let (st, runs) = send_json(&app, Method::GET, &format!("{mr}/pipelines"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(runs, json!([]));
    }

    #[tokio::test]
    async fn pipelines_history_endpoints_e2e() {
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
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

        // Repo pipelines returns >= 2 runs across MR !1 (fail) & MR !2 (warn)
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
            && r["overallStatus"] == "warn"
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
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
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
            "/api/v1/docs/ws%3ajk-rechnoy%3amain/commit/intent",
            Some(json!({"baseRevision":1,"intent":{"type":"createStorey","buildingId":"bldg:1","name":"Illegal","height":3.0}})),
        )
        .await;
        assert_eq!(st_mut, StatusCode::FORBIDDEN);
        assert_eq!(err_body["code"], "PROTECTED_BRANCH");

        let (st, _) = send_json(
            &app,
            Method::POST,
            "/api/v1/docs/ws%3Ajk-rechnoy%3Amain/query",
            Some(json!({})),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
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

        let (_, updated) = send_json(
            &app,
            Method::GET,
            &format!("/factory/api/v1/repos/jk-rechnoy/mrs/{mr_num}"),
            None,
        )
        .await;
        assert_eq!(
            updated["latestGateRun"]["deltaClashes"]["newClashes"],
            json!([])
        );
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

    #[tokio::test]
    async fn project_norms_agree_across_studio_commits_and_ci_and_detect_worsening() {
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
        seed_demo_repo(&state, false).unwrap();
        let app = build_factory_router(state, FactoryServerConfig::default());
        let root = "/factory/api/v1/repos/jk-rechnoy";
        let ws = "/api/v1/docs/ws%3Ajk-rechnoy%3Amain";
        let url = format!("{root}/standards");
        let (_, mut cfg) = send_json(&app, Method::GET, &url, None).await;
        cfg["norms"]["blockOnRegressions"] = json!(true);
        cfg["norms"]["blockOnBaseline"] = json!(false);
        cfg["norms"]["config"]["fire"]["minEgressDoorWidthM"] = json!(1.1);
        cfg["norms"]["config"]["insolation"]["latitudeDeg"] = json!(54.);
        cfg["norms"]["config"]["insolation"]["longitudeDeg"] = json!(33.);
        let mut bad = cfg.clone();
        bad["norms"]["config"]["insolation"]["stepMinutes"] = json!(0);
        let (st, _) = send_json(&app, Method::PUT, &url, Some(bad)).await;
        assert!(st.is_client_error());
        let (st, saved) = send_json(&app, Method::PUT, &url, Some(cfg.clone())).await;
        assert_eq!(st, StatusCode::OK, "{saved}");
        let query = json!({"action":"norms"});
        let (st, expected) = send_json(
            &app,
            Method::GET,
            &format!("{root}/commits/main/norms"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(expected["config"], cfg["norms"]["config"]);
        assert_eq!(expected["insolation"]["worldSource"], "override");
        for (method, path, body) in [
            (Method::GET, format!("{ws}/norms"), None),
            (Method::POST, format!("{ws}/design"), Some(query.clone())),
            (
                Method::POST,
                format!("{root}/design"),
                Some(json!({"query":query,"head":"main"})),
            ),
        ] {
            let (st, got) = send_json(&app, method, &path, body).await;
            assert_eq!(st, StatusCode::OK, "{path}");
            assert_eq!(got, expected, "{path}");
        }

        let name = "qa/narrow";
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("{root}/branches"),
            Some(json!({"name":name})),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        let (st, res) = send_json(
            &app,
            Method::POST,
            &format!("{root}/branches/intent"),
            Some(json!({
                "branch":name, "commit":true,
                "intent":{"type":"updateOpening","id":"open:1_d_se","width":0.4}
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{res}");
        let (st, detail) = send_json(
            &app,
            Method::POST,
            &format!("{root}/mrs"),
            Some(json!({"title":"Narrow door","sourceBranch":name,"targetBranch":"main"})),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
        fn norms_gate(detail: &Value) -> &Value {
            detail["latestGateRun"]["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|g| g["id"] == "norms")
                .unwrap()
        }
        let gate = norms_gate(&detail);
        assert_eq!(gate["details"]["report"]["config"], expected["config"]);
        assert_eq!(gate["status"], "fail");
        let change = gate["details"]["worsened"]
            .as_array()
            .unwrap()
            .iter()
            .find(|delta| delta["after"]["entityIds"][0] == "open:1_d_se")
            .unwrap();
        assert_eq!(change["before"]["measured"], 1.);
        assert_eq!(change["after"]["measured"], 0.4);
        assert_eq!(change["after"]["limit"], 1.1);
        assert_eq!(detail["mergeCheck"]["canMerge"], false);
        cfg["norms"]["blockOnRegressions"] = json!(false);
        let (st, _) = send_json(&app, Method::PUT, &url, Some(cfg)).await;
        assert_eq!(st, StatusCode::OK);
        let number = detail["mr"]["number"].as_u64().unwrap();
        let (_, detail) = send_json(&app, Method::GET, &format!("{root}/mrs/{number}"), None).await;
        assert_eq!(norms_gate(&detail)["status"], "warn");
    }

    #[tokio::test]
    async fn sync_preserves_dirty_workspace_and_checks_the_reviewed_revision() {
        let state = FactoryState::in_memory().unwrap();
        seed_demo_repo(&state, false).unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());
        let url = "/factory/api/v1/repos/jk-rechnoy/branches";
        let (_, branch) =
            send_json(&app, Method::POST, url, Some(json!({"name":"qa/draft"}))).await;
        let doc = branch["workspaceDocId"].as_str().unwrap();
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("{url}/intent"),
            Some(json!({
                "branch":"qa/draft",
                "intent":{"type":"updateSpace","id":"space:2_kitchen_nw","name":"Черновик"}
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, err) = send_json(
            &app,
            Method::POST,
            &format!("{url}/intent"),
            Some(json!({
                "branch":"qa/draft","commit":true,
                "intent":{"type":"updateSpace","id":"space:1_living_sw","name":"Other"}
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "WORKSPACE_DIRTY");
        let (st, _) = send_json(
            &app,
            Method::POST,
            "/factory/api/v1/repos/jk-rechnoy/mrs/2/merge",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let sync = format!("{url}/sync");
        let (st, err) = send_json(
            &app,
            Method::POST,
            &sync,
            Some(json!({"branch":"qa/draft"})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "WORKSPACE_DIRTY");
        let live = state.engine.get_snapshot(doc).unwrap();
        assert_eq!(live.entities["space:2_kitchen_nw"].name(), "Черновик");
        let (_, commit) = send_json(
            &app,
            Method::POST,
            &format!("{url}/commit"),
            Some(json!({"branch":"qa/draft","message":"save"})),
        )
        .await;
        let (st, _) = send_json(
            &app,
            Method::POST,
            &sync,
            Some(json!({"branch":"qa/draft","expectedRevision":live.revision-1})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, result) = send_json(
            &app,
            Method::POST,
            &sync,
            Some(json!({"branch":"qa/draft","expectedRevision":live.revision})),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{result}");
        assert_eq!(result["status"], "synced");
        assert_eq!(result["commit"]["parents"][0], commit["hash"]);
        assert_eq!(result["branch"]["dirty"]["isDirty"], false);
        assert_eq!(
            state.engine.get_snapshot(doc).unwrap().entities["space:2_kitchen_nw"].name(),
            "Черновик"
        );
    }

    #[tokio::test]
    async fn opening_batch_checks_dirty_stale_and_remaining_slab_clashes() {
        let state = FactoryState::in_memory()
            .unwrap()
            .with_automatic_checks(true);
        seed_demo_repo(&state, false).unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());
        let base = "/factory/api/v1/repos/jk-rechnoy";
        let (_, branch) = send_json(
            &app,
            Method::POST,
            &format!("{base}/branches"),
            Some(json!({"name":"qa/cuts"})),
        )
        .await;
        let doc = branch["workspaceDocId"].as_str().unwrap();
        let intent = format!("{base}/branches/intent");
        let mut items = Vec::new();
        for (i, x) in [1, 3].iter().enumerate() {
            for (end, z) in [1.5, 4.5].iter().enumerate() {
                items.push(json!({"intent":{
                    "type":"createMepNode","id":format!("mnode:qa{i}{end}"),
                    "systemId":"sys:hvac","name":"qa","position":[x,1,z],
                    "kind":"freeEnd","storeyId":"storey:1"
                }}));
            }
            items.push(json!({"intent":{
                "type":"createMepSegment","systemId":"sys:hvac","name":"qa",
                "kind":"duct","typeId":"prof:duct",
                "startNodeId":format!("mnode:qa{i}0"),"endNodeId":format!("mnode:qa{i}1")
            }}));
        }
        let (st, _) = send_json(
            &app,
            Method::POST,
            &intent,
            Some(json!({"branch":"qa/cuts","commit":true,"intent":{"type":"batch","items":items}})),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (_, mr) = send_json(
            &app,
            Method::POST,
            &format!("{base}/mrs"),
            Some(json!({"title":"slab","sourceBranch":"qa/cuts","targetBranch":"main"})),
        )
        .await;
        let mr_url = format!("{base}/mrs/{}", mr["mr"]["number"]);
        let ot = format!("{mr_url}/opening-tasks");
        let generate = format!("{ot}/generate");
        let apply = format!("{ot}/apply");
        let (_, tasks) = send_json(&app, Method::POST, &generate, None).await;
        assert_eq!(tasks.as_array().unwrap().len(), 2);
        for task in tasks.as_array().unwrap() {
            assert_eq!(task["hostKind"], "slab");
            let (st, _) = send_json(
                &app,
                Method::POST,
                &format!("{ot}/{}/decision", task["id"].as_str().unwrap()),
                Some(json!({"status":"approved"})),
            )
            .await;
            assert_eq!(st, StatusCode::OK);
        }
        let (st, _) = send_json(
            &app,
            Method::POST,
            &intent,
            Some(json!({
                "branch":"qa/cuts",
                "intent":{"type":"updateSpace","id":"space:2_kitchen_nw","name":"Черновик"}
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (_, err) = send_json(&app, Method::POST, &apply, None).await;
        assert_eq!(err["code"], "WORKSPACE_DIRTY");
        let (st, _) = send_json(
            &app,
            Method::POST,
            &format!("{base}/branches/reset"),
            Some(json!({
                "branch":"qa/cuts",
                "expectedRevision":state.engine.get_snapshot(doc).unwrap().revision
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let move_end = |z: f64| {
            json!({
                "branch":"qa/cuts","commit":true,
                "intent":{"type":"updateMepNode","id":"mnode:qa01","position":[1,1,z]}
            })
        };
        let (st, _) = send_json(&app, Method::POST, &intent, Some(move_end(2.0))).await;
        assert_eq!(st, StatusCode::OK);
        let before = state.engine.get_snapshot(doc).unwrap();
        let (st, err) = send_json(&app, Method::POST, &apply, None).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(err["code"], "STALE_OPENING_TASK");
        assert_eq!(
            before.revision,
            state.engine.get_snapshot(doc).unwrap().revision
        );
        let (_, tasks) = send_json(&app, Method::POST, &generate, None).await;
        assert!(tasks
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["status"] == "obsolete"));
        send_json(&app, Method::POST, &intent, Some(move_end(4.5))).await;
        let (_, tasks) = send_json(&app, Method::POST, &generate, None).await;
        let pending = tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["status"] == "pending")
            .unwrap();
        send_json(
            &app,
            Method::POST,
            &format!("{ot}/{}/decision", pending["id"].as_str().unwrap()),
            Some(json!({"status":"approved"})),
        )
        .await;
        let rev = state.engine.get_snapshot(doc).unwrap().revision;
        let (st, applied) = send_json(&app, Method::POST, &apply, None).await;
        assert_eq!(st, StatusCode::OK, "{applied}");
        assert_eq!(applied["appliedCount"], 2);
        let after = state.engine.get_snapshot(doc).unwrap();
        assert_eq!(after.revision, rev + 1);
        assert!(bimbo_engine::detect_clashes(&after, 0.).is_empty());
        let (_, result) = send_json(&app, Method::GET, &mr_url, None).await;
        assert_eq!(
            result["latestGateRun"]["deltaClashes"]["newClashes"],
            json!([])
        );
        assert_eq!(
            send_json(&app, Method::POST, &apply, None).await.1["code"],
            "NO_APPROVED_TASKS"
        );
    }

    async fn send_with_headers(
        app: &Router,
        method: Method,
        uri: &str,
        req_headers: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut builder = Request::builder().method(method).uri(uri);
        for (name, value) in req_headers {
            builder = builder.header(*name, *value);
        }
        let req = match body {
            Some(raw) => builder
                .header("content-type", "application/json")
                .body(Body::from(raw))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let resp = app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = to_bytes(resp.into_body(), 32 * 1024 * 1024).await.unwrap();
        (status, headers, bytes.to_vec())
    }

    fn gunzip_bytes(compressed: &[u8]) -> Vec<u8> {
        use std::io::Read;
        let mut decoder = flate2::read::GzDecoder::new(compressed);
        let mut out = Vec::new();
        decoder.read_to_end(&mut out).unwrap();
        out
    }

    #[tokio::test]
    async fn create_repo_accepts_payload_larger_than_2_mib() {
        let state = FactoryState::in_memory().unwrap();
        let app = build_factory_router(state, FactoryServerConfig::default());

        let mut model = bimbo_schema::BimboModel::empty_site("site:main", "Big Site");
        let filler_desc = "x".repeat(200);
        for i in 0..10_000 {
            let mat_id = format!("mat:bulk_{i:05}");
            model.entities.insert(
                mat_id.clone(),
                Arc::new(bimbo_schema::Entity::Material(
                    bimbo_schema::MaterialEntity {
                        id: mat_id,
                        name: format!("Bulk Material {i:05} {filler_desc}"),
                        parent: Some("site:main".to_owned()),
                        meta: bimbo_schema::EntityMeta::default(),
                        category: bimbo_schema::MaterialCategory::Concrete,
                        color: "#94A3B8".to_owned(),
                        opacity: 1.0,
                        density_kg_m3: None,
                        thermal_conductivity_wmk: None,
                        fire_class: None,
                        strength_grade: None,
                    },
                )),
            );
        }

        let payload = serde_json::to_vec(&json!({
            "slug": "large-import",
            "name": "Large Import",
            "description": "Tests >2 MiB body limit on POST /factory/api/v1/repos",
            "model": model,
        }))
        .unwrap();
        assert!(
            payload.len() > 2_200_000,
            "expected > 2.1 MiB payload, got {} bytes",
            payload.len()
        );

        let (st, _, body) = send_with_headers(
            &app,
            Method::POST,
            "/factory/api/v1/repos",
            &[],
            Some(payload),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let created: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(created["repo"]["slug"], "large-import");
    }

    #[tokio::test]
    async fn commit_render_plan_v2_immutable_etag_304_and_gzip() {
        let state = FactoryState::in_memory().unwrap();
        seed_demo_repo(&state, false).unwrap();
        let app = build_factory_router(state, FactoryServerConfig::default());

        let (st, commit) = send_json(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/commits/main",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let hash = commit["commit"]["hash"].as_str().unwrap();

        let uri = format!(
            "/factory/api/v1/repos/jk-rechnoy/commits/{hash}/render-plan?binary=true&v=2&quality=review"
        );
        let (st, headers, raw) = send_with_headers(&app, Method::GET, &uri, &[], None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(&raw[..4], b"BMBP");
        assert_eq!(u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]), 2);
        let decoded = bimbo_render_plan::decode_render_plan_binary_with_metadata(&raw).unwrap();
        assert!(!decoded.plan.templates.is_empty());
        assert!(!decoded.plan.template_instances.is_empty());

        let etag = headers
            .get(axum::http::header::ETAG)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let cache_control = headers
            .get(axum::http::header::CACHE_CONTROL)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(
            cache_control.contains("immutable"),
            "expected immutable Cache-Control, got {cache_control}"
        );

        // Conditional request returns 304 Not Modified
        let (st_304, _, body_304) =
            send_with_headers(&app, Method::GET, &uri, &[("If-None-Match", &etag)], None).await;
        assert_eq!(st_304, StatusCode::NOT_MODIFIED);
        assert!(body_304.is_empty());

        // Accept-Encoding: gzip returns pre-compressed BMBP v2 payload
        let (st_gz, hdrs_gz, body_gz) = send_with_headers(
            &app,
            Method::GET,
            &uri,
            &[("Accept-Encoding", "gzip")],
            None,
        )
        .await;
        assert_eq!(st_gz, StatusCode::OK);
        assert_eq!(
            hdrs_gz
                .get(axum::http::header::CONTENT_ENCODING)
                .and_then(|v| v.to_str().ok()),
            Some("gzip")
        );
        assert_eq!(gunzip_bytes(&body_gz), raw);
    }

    #[tokio::test]
    async fn mr_render_plan_scoped_changes_context_and_compact_diff() {
        let state = FactoryState::in_memory().unwrap();
        seed_demo_repo(&state, false).unwrap();
        let app = build_factory_router(state.clone(), FactoryServerConfig::default());

        // 1. Compact MR diff omits "after", clears "unchangedIds", and preserves "parent" on openings
        let (st_c, hdrs_c, compact_gz) = send_with_headers(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1?compact=true&preview=true",
            &[("Accept-Encoding", "gzip")],
            None,
        )
        .await;
        assert_eq!(st_c, StatusCode::OK);
        assert_eq!(
            hdrs_c
                .get(axum::http::header::CONTENT_ENCODING)
                .and_then(|v| v.to_str().ok()),
            Some("gzip")
        );
        let compact_json: Value = serde_json::from_slice(&gunzip_bytes(&compact_gz)).unwrap();
        assert_eq!(compact_json["diff"]["unchangedIds"], json!([]));
        assert!(compact_json["diff"]["unchangedCount"].as_u64().unwrap() > 0);
        let added = compact_json["diff"]["added"].as_array().unwrap();
        assert!(!added.is_empty());
        for item in added {
            assert!(
                item.get("after").is_none(),
                "compact diff added item must omit 'after': {item}"
            );
        }
        let added_opening = added
            .iter()
            .find(|item| item["entityType"] == "Opening")
            .expect("MR #1 should include an added opening");
        assert!(
            added_opening["parent"]
                .as_str()
                .is_some_and(|p| !p.is_empty()),
            "compact diff must preserve 'parent' on added opening: {added_opening}"
        );

        // 2. Scoped incremental MR render-plan (changes vs full vs context)
        let full_uri =
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/render-plan?side=head&scope=full&binary=true&v=2&quality=review";
        let changes_uri =
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/render-plan?side=head&scope=changes&binary=true&v=2&quality=review";
        let context_uri =
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/render-plan?side=head&scope=context&binary=true&v=2&quality=review";

        let (st_f, _, full_bytes) = send_with_headers(&app, Method::GET, full_uri, &[], None).await;
        assert_eq!(st_f, StatusCode::OK);
        assert_eq!(
            u32::from_le_bytes([full_bytes[4], full_bytes[5], full_bytes[6], full_bytes[7]]),
            2
        );
        let full_dec =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&full_bytes).unwrap();

        let (st_ch, hdrs_ch, changes_bytes) =
            send_with_headers(&app, Method::GET, changes_uri, &[], None).await;
        assert_eq!(st_ch, StatusCode::OK);
        assert_eq!(
            u32::from_le_bytes([
                changes_bytes[4],
                changes_bytes[5],
                changes_bytes[6],
                changes_bytes[7]
            ]),
            2
        );
        let changes_dec =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&changes_bytes).unwrap();

        let (st_ctx, _, context_bytes) =
            send_with_headers(&app, Method::GET, context_uri, &[], None).await;
        assert_eq!(st_ctx, StatusCode::OK);
        assert_eq!(
            u32::from_le_bytes([
                context_bytes[4],
                context_bytes[5],
                context_bytes[6],
                context_bytes[7]
            ]),
            2
        );
        let context_dec =
            bimbo_render_plan::decode_render_plan_binary_with_metadata(&context_bytes).unwrap();

        let total_items = |plan: &bimbo_render_plan::RenderPlan| {
            plan.meshes.len() + plan.instances.len() + plan.template_instances.len()
        };
        assert!(
            total_items(&changes_dec.plan) > 0,
            "expected non-empty changes render plan"
        );
        assert!(
            total_items(&context_dec.plan) > 0,
            "expected non-empty context render plan"
        );
        assert!(
            total_items(&changes_dec.plan) < total_items(&full_dec.plan),
            "expected scope=changes ({}) < scope=full ({})",
            total_items(&changes_dec.plan),
            total_items(&full_dec.plan)
        );
        assert_eq!(
            total_items(&changes_dec.plan) + total_items(&context_dec.plan),
            total_items(&full_dec.plan)
        );

        // Conditional ETag on MR render-plan
        let mr_etag = hdrs_ch
            .get(axum::http::header::ETAG)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let (st_mr_304, _, _) = send_with_headers(
            &app,
            Method::GET,
            changes_uri,
            &[("If-None-Match", &mr_etag)],
            None,
        )
        .await;
        assert_eq!(st_mr_304, StatusCode::NOT_MODIFIED);

        // Unknown scope rejected with 400 Bad Request
        let (st_bad, _, _) = send_with_headers(
            &app,
            Method::GET,
            "/factory/api/v1/repos/jk-rechnoy/mrs/1/render-plan?scope=invalid",
            &[],
            None,
        )
        .await;
        assert_eq!(st_bad, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn review_snapshot_cache_evicts_lru_beyond_capacity() {
        let state = FactoryState::in_memory().unwrap();
        seed_demo_repo(&state, false).unwrap();
        let repo = state
            .lock_vcs()
            .unwrap()
            .get_repo_by_slug("jk-rechnoy")
            .unwrap();
        let base_snap = state
            .get_or_build_review_snapshot(&repo.id, 1, false)
            .unwrap();

        let lru = ReviewSnapshotCache::new(8);
        let mk_key = |i: u64| ReviewSnapshotKey {
            repo_id: repo.id.clone(),
            mr_number: i,
            base_commit: format!("base-{i}"),
            head_commit: format!("head-{i}"),
            draft_revision: None,
            preview: false,
        };
        for i in 0..8 {
            lru.insert(mk_key(i), Arc::clone(&base_snap));
        }
        assert_eq!(lru.len(), 8);
        // Touch key 0 so key 1 becomes the least recently used entry
        assert!(lru.get(&mk_key(0)).is_some());
        lru.insert(mk_key(8), Arc::clone(&base_snap));
        assert_eq!(lru.len(), 8);
        assert!(lru.get(&mk_key(0)).is_some());
        assert!(lru.get(&mk_key(1)).is_none());
    }
}
