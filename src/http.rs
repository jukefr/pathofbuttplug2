use crate::config::{
    AppConfig, HapticStep, ServerMode, load_config_without_creating, save_config,
    validate_intiface_url,
};
use crate::intiface::HapticBridge;
use crate::service::{LootEvent, LootHapticsService, TriggerResult};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::watch;

#[derive(Clone)]
pub struct HttpAppState {
    pub config_path: PathBuf,
    pub bridge: Arc<dyn HapticBridge>,
    pub service: Arc<LootHapticsService>,
    pub config_reload_tx: Option<watch::Sender<AppConfig>>,
    pub ui_mode: &'static str,
    pub ui_show_cb: Option<Arc<dyn Fn(Option<String>) + Send + Sync>>,
    pub shutdown_tx: Option<watch::Sender<bool>>,
}

pub fn build_router(state: HttpAppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/status", get(status))
        .route("/config", get(config))
        .route("/config/reload", post(config_reload))
        .route("/events", get(events))
        .route("/event", post(trigger_event))
        .route("/stop", post(emergency_stop))
        .route("/intiface/connect", post(intiface_connect))
        .route("/intiface/disconnect", post(intiface_disconnect))
        .route("/bridge/scan/start", post(bridge_scan_start))
        .route("/bridge/scan/stop", post(bridge_scan_stop))
        .route("/bridge/select", post(bridge_select_device))
        .route("/bridge/test", post(bridge_test_pulse))
        .route("/ui/show", post(ui_show))
        .route("/shutdown", post(daemon_shutdown))
        .with_state(state)
}

async fn index(State(state): State<HttpAppState>) -> Json<Value> {
    Json(json!({
        "name": "pathofbuttplug2",
        "version": env!("CARGO_PKG_VERSION"),
        "uiMode": state.ui_mode,
        "configPath": state.config_path,
        "routes": [
            "GET /",
            "GET /health",
            "GET /status",
            "GET /config",
            "POST /config/reload",
            "GET /events",
            "POST /event",
            "POST /stop",
            "POST /intiface/connect",
            "POST /intiface/disconnect",
            "POST /bridge/scan/start",
            "POST /bridge/scan/stop",
            "POST /bridge/select",
            "POST /bridge/test",
            "POST /ui/show",
            "POST /shutdown"
        ]
    }))
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": env!("CARGO_PKG_VERSION") }))
}

async fn status(State(state): State<HttpAppState>) -> Json<Value> {
    let cfg = state.service.config().await;
    let bridge = state.bridge.status().await;
    let service = state.service.state().await;
    Json(json!({
        "configPath": state.config_path,
        "uiMode": state.ui_mode,
        "config": cfg,
        "bridge": bridge,
        "service": service,
    }))
}

async fn config(State(state): State<HttpAppState>) -> Json<Value> {
    let cfg = state.service.config().await;
    Json(serde_json::to_value(cfg).unwrap_or_else(|_| json!({})))
}

async fn config_reload(State(state): State<HttpAppState>) -> impl IntoResponse {
    let (mut reloaded, existed) = match load_config_without_creating(&state.config_path) {
        Ok(res) => res,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": format!("Failed to load config: {err}") })),
            );
        }
    };
    if !existed {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({
                "ok": false,
                "error": format!("Config file does not exist at {}", state.config_path.display()),
            })),
        );
    }
    if reloaded.server_mode == ServerMode::External {
        match validate_intiface_url(&reloaded.intiface_url) {
            Ok(valid) => reloaded.intiface_url = valid,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": err.to_string() })),
                );
            }
        }
    }

    let previous = state.service.config().await;
    let bridge_changed = reloaded.server_mode != previous.server_mode
        || reloaded.intiface_url != previous.intiface_url
        || reloaded.embedded != previous.embedded;

    state.service.update_config(reloaded.clone()).await;
    if let Some(ref tx) = state.config_reload_tx {
        let _ = tx.send(reloaded.clone());
    }
    if bridge_changed {
        let br = state.bridge.clone();
        tokio::spawn(async move {
            let _ = br.connect().await;
        });
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "bridge_changed": bridge_changed,
            "bridge": state.bridge.status().await,
        })),
    )
}

async fn events(State(state): State<HttpAppState>) -> Json<Value> {
    let history = state.service.history().await;
    Json(json!({ "events": history }))
}

async fn intiface_connect(State(state): State<HttpAppState>) -> impl IntoResponse {
    match state.bridge.connect().await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "bridge": state.bridge.status().await })),
        ),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": err.to_string() })),
        ),
    }
}

async fn intiface_disconnect(State(state): State<HttpAppState>) -> impl IntoResponse {
    let _ = state.bridge.disconnect().await;
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "bridge": state.bridge.status().await })),
    )
}

async fn bridge_scan_start(State(state): State<HttpAppState>) -> impl IntoResponse {
    match state.bridge.start_scanning().await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "bridge": state.bridge.status().await })),
        ),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": err.to_string() })),
        ),
    }
}

async fn bridge_scan_stop(State(state): State<HttpAppState>) -> impl IntoResponse {
    match state.bridge.stop_scanning().await {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "bridge": state.bridge.status().await })),
        ),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": err.to_string() })),
        ),
    }
}

#[derive(Debug, Deserialize)]
struct SelectDeviceRequest {
    #[serde(default)]
    device_name: Option<String>,
}

async fn bridge_select_device(
    State(state): State<HttpAppState>,
    payload: Result<Json<SelectDeviceRequest>, axum::extract::rejection::JsonRejection>,
) -> impl IntoResponse {
    let Json(req) = match payload {
        Ok(r) => r,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": format!("Invalid JSON body: {err}") })),
            );
        }
    };

    let clean = req
        .device_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut cfg = state.service.config().await;
    cfg.device_name = clean;
    if let Err(err) = save_config(&cfg, &state.config_path) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": format!("Failed to save config: {err}") })),
        );
    }
    state.service.update_config(cfg.clone()).await;
    if let Some(ref tx) = state.config_reload_tx {
        let _ = tx.send(cfg);
    }
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "bridge": state.bridge.status().await })),
    )
}

#[derive(Debug, Default, Deserialize)]
struct TestPulseRequest {
    #[serde(default)]
    tier: Option<String>,
}

async fn bridge_test_pulse(State(state): State<HttpAppState>, body: Bytes) -> impl IntoResponse {
    let req: TestPulseRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
        TestPulseRequest::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(parsed) => parsed,
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "ok": false, "error": format!("Invalid JSON body: {err}") })),
                );
            }
        }
    };

    let cfg = state.service.config().await;
    let result = if let Some(raw_tier) = req.tier.filter(|s| !s.trim().is_empty()) {
        let tier_key = raw_tier.trim().to_lowercase();
        let Some(profile) = cfg.tiers.get(&tier_key) else {
            let res = TriggerResult {
                accepted: false,
                reason: Some(format!("Unknown tier: {raw_tier}")),
                profile: None,
                preempted: false,
            };
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::to_value(res).unwrap_or_else(|_| json!({}))),
            );
        };
        state
            .service
            .preview_pattern(
                &tier_key,
                &format!("CLI Test ({})", profile.label),
                &profile.steps,
                &cfg.safety,
            )
            .await
    } else {
        let steps = [HapticStep {
            intensity: 0.35,
            duration_ms: 240,
            pause_ms: 0,
        }];
        state
            .service
            .preview_pattern("pair_test", "Pair Confirmation", &steps, &cfg.safety)
            .await
    };
    let status = status_from_result(&result);
    (
        status,
        Json(serde_json::to_value(result).unwrap_or_else(|_| json!({}))),
    )
}

async fn emergency_stop(State(state): State<HttpAppState>) -> impl IntoResponse {
    match state.service.emergency_stop().await {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": err.to_string() })),
        ),
    }
}

#[derive(Debug, Default, Deserialize)]
struct UiShowRequest {
    #[serde(default)]
    tab: Option<String>,
}

async fn ui_show(State(state): State<HttpAppState>, body: Bytes) -> impl IntoResponse {
    let tab = if body.iter().all(|b| b.is_ascii_whitespace()) {
        None
    } else {
        serde_json::from_slice::<UiShowRequest>(&body)
            .ok()
            .and_then(|req| req.tab)
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
    };
    if let Some(ref show_cb) = state.ui_show_cb {
        show_cb(tab);
        (
            StatusCode::OK,
            Json(json!({ "ok": true, "uiMode": state.ui_mode })),
        )
    } else {
        (
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "error": format!("Running daemon ({}) does not host a desktop window", state.ui_mode),
            })),
        )
    }
}

async fn daemon_shutdown(State(state): State<HttpAppState>) -> impl IntoResponse {
    let _ = state.service.emergency_stop().await;
    if let Some(ref tx) = state.shutdown_tx {
        let _ = tx.send(true);
        (StatusCode::ACCEPTED, Json(json!({ "ok": true })))
    } else {
        (
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "error": "This server instance does not accept remote shutdown",
            })),
        )
    }
}

async fn trigger_event(
    State(state): State<HttpAppState>,
    payload: Result<Json<LootEvent>, axum::extract::rejection::JsonRejection>,
) -> impl IntoResponse {
    let Json(event) = match payload {
        Ok(ev) => ev,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": format!("Invalid JSON body: {err}") })),
            );
        }
    };

    if event.tier.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Missing loot tier." })),
        );
    }

    let result = state.service.trigger(event).await;
    let status = status_from_result(&result);
    (
        status,
        Json(serde_json::to_value(result).unwrap_or_else(|_| json!({}))),
    )
}

fn status_from_result(result: &TriggerResult) -> StatusCode {
    if result.accepted {
        return StatusCode::ACCEPTED;
    }
    let reason = result.reason.as_deref().unwrap_or("");
    if reason.contains("cooling down") || reason.contains("already active") {
        StatusCode::TOO_MANY_REQUESTS
    } else if reason.contains("Cancelled")
        || reason.contains("Preempted")
        || reason.contains("is disabled")
        || reason.contains("no vibration steps")
    {
        StatusCode::CONFLICT
    } else if reason.contains("Unknown tier") {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, HapticStep};
    use crate::intiface::{BridgeStatus, BridgeTarget};
    use async_trait::async_trait;
    use axum::body::Body;
    use axum::http::Request;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::sync::watch;
    use tower::ServiceExt;

    struct StubBridge {
        connected: AtomicBool,
        connects: AtomicUsize,
        disconnects: AtomicUsize,
        stops: AtomicUsize,
    }

    impl StubBridge {
        fn new() -> Self {
            Self {
                connected: AtomicBool::new(false),
                connects: AtomicUsize::new(0),
                disconnects: AtomicUsize::new(0),
                stops: AtomicUsize::new(0),
            }
        }
    }

    #[async_trait]
    impl HapticBridge for StubBridge {
        async fn status(&self) -> BridgeStatus {
            BridgeStatus {
                connected: self.connected.load(Ordering::Relaxed),
                url: "ws://stub".into(),
                ..Default::default()
            }
        }
        async fn connected(&self) -> bool {
            self.connected.load(Ordering::Relaxed)
        }
        async fn connect(&self) -> anyhow::Result<()> {
            self.connected.store(true, Ordering::Relaxed);
            self.connects.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        async fn disconnect(&self) -> anyhow::Result<()> {
            self.connected.store(false, Ordering::Relaxed);
            self.disconnects.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        async fn stop_all(&self) -> anyhow::Result<()> {
            self.stops.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        async fn start_scanning(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn stop_scanning(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_target(&self, _target: BridgeTarget) {}
        async fn play_pattern(
            &self,
            _steps: &[HapticStep],
            _cancel: watch::Receiver<bool>,
        ) -> anyhow::Result<bool> {
            Ok(true)
        }
    }

    #[tokio::test]
    async fn accepts_events_and_serves_status_and_stop() {
        let bridge = Arc::new(StubBridge::new());
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            AppConfig::default(),
        ));
        let app = build_router(HttpAppState {
            config_path: PathBuf::from("/tmp/config.toml"),
            bridge: bridge.clone(),
            service,
            config_reload_tx: None,
            ui_mode: "test",
            ui_show_cb: None,
            shutdown_tx: None,
        });

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/event")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"tier":"rare","label":"Chest"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::ACCEPTED);

        let conn = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/intiface/connect")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(conn.status(), StatusCode::OK);

        let stop = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/stop")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stop.status(), StatusCode::OK);
        assert_eq!(bridge.stops.load(Ordering::Relaxed), 1);

        let disconn = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/intiface/disconnect")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(disconn.status(), StatusCode::OK);
        assert_eq!(bridge.disconnects.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn disabled_tier_returns_conflict_status() {
        let bridge = Arc::new(StubBridge::new());
        let mut cfg = AppConfig::default();
        cfg.tiers.get_mut("trash").unwrap().enabled = false;
        let service = Arc::new(LootHapticsService::new(bridge.clone(), cfg));
        let app = build_router(HttpAppState {
            config_path: PathBuf::from("/tmp/config.toml"),
            bridge,
            service,
            config_reload_tx: None,
            ui_mode: "test",
            ui_show_cb: None,
            shutdown_tx: None,
        });

        let resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/event")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"tier":"trash"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn bridge_scan_and_select_endpoints_update_config_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("config.toml");
        let bridge = Arc::new(StubBridge::new());
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            AppConfig::default(),
        ));
        let (reload_tx, reload_rx) = watch::channel(AppConfig::default());
        let app = build_router(HttpAppState {
            config_path: cfg_path.clone(),
            bridge,
            service: service.clone(),
            config_reload_tx: Some(reload_tx),
            ui_mode: "test",
            ui_show_cb: None,
            shutdown_tx: None,
        });

        let scan_start = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bridge/scan/start")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(scan_start.status(), StatusCode::OK);

        let select = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bridge/select")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"device_name":"Lovense Lush"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(select.status(), StatusCode::OK);
        assert_eq!(
            service.config().await.device_name.as_deref(),
            Some("Lovense Lush")
        );
        assert_eq!(
            reload_rx.borrow().device_name.as_deref(),
            Some("Lovense Lush")
        );
        assert!(cfg_path.exists());

        let scan_stop = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bridge/scan/stop")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(scan_stop.status(), StatusCode::OK);

        let pulse = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bridge/test")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pulse.status(), StatusCode::ACCEPTED);

        let tier_pulse = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bridge/test")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"tier":"rare"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(tier_pulse.status(), StatusCode::ACCEPTED);

        let bad_tier = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/bridge/test")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"tier":"nope"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_tier.status(), StatusCode::UNPROCESSABLE_ENTITY);

        // Mutate config.toml externally (simulating CLI `server mode embedded`) and POST /config/reload.
        let mut updated_on_disk = service.config().await;
        updated_on_disk.server_mode = ServerMode::Embedded;
        save_config(&updated_on_disk, &cfg_path).unwrap();

        let reload = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/config/reload")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(reload.status(), StatusCode::OK);
        assert_eq!(service.config().await.server_mode, ServerMode::Embedded);
        assert_eq!(reload_rx.borrow().server_mode, ServerMode::Embedded);
    }

    #[tokio::test]
    async fn ui_show_and_shutdown_endpoints_trigger_callbacks_and_emergency_stop() {
        let bridge = Arc::new(StubBridge::new());
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            AppConfig::default(),
        ));
        let shown = Arc::new(AtomicUsize::new(0));
        let shown_tab = Arc::new(std::sync::Mutex::new(None::<String>));
        let shown_cb = shown.clone();
        let shown_tab_cb = shown_tab.clone();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let app = build_router(HttpAppState {
            config_path: PathBuf::from("/tmp/config.toml"),
            bridge: bridge.clone(),
            service,
            config_reload_tx: None,
            ui_mode: "desktop",
            ui_show_cb: Some(Arc::new(move |tab| {
                shown_cb.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut g) = shown_tab_cb.lock() {
                    *g = tab;
                }
            })),
            shutdown_tx: Some(shutdown_tx),
        });

        let show_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/ui/show")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(show_resp.status(), StatusCode::OK);
        assert_eq!(shown.load(Ordering::Relaxed), 1);
        assert_eq!(*shown_tab.lock().unwrap(), None);

        let wiz_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/ui/show")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"tab":"wizard"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wiz_resp.status(), StatusCode::OK);
        assert_eq!(shown.load(Ordering::Relaxed), 2);
        assert_eq!(shown_tab.lock().unwrap().as_deref(), Some("wizard"));

        let quit_resp = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/shutdown")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(quit_resp.status(), StatusCode::ACCEPTED);
        assert!(*shutdown_rx.borrow());
        assert_eq!(bridge.stops.load(Ordering::Relaxed), 1);
    }
}
