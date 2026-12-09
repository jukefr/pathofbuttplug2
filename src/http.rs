use crate::intiface::HapticBridge;
use crate::service::{LootEvent, LootHapticsService, TriggerResult};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct HttpAppState {
    pub config_path: PathBuf,
    pub bridge: Arc<dyn HapticBridge>,
    pub service: Arc<LootHapticsService>,
}

pub fn build_router(state: HttpAppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/status", get(status))
        .route("/config", get(config))
        .route("/events", get(events))
        .route("/event", post(trigger_event))
        .route("/stop", post(emergency_stop))
        .route("/intiface/connect", post(intiface_connect))
        .route("/intiface/disconnect", post(intiface_disconnect))
        .with_state(state)
}

async fn index(State(state): State<HttpAppState>) -> Json<Value> {
    Json(json!({
        "name": "poe2-buttplug",
        "version": env!("CARGO_PKG_VERSION"),
        "configPath": state.config_path,
        "routes": [
            "GET /",
            "GET /health",
            "GET /status",
            "GET /config",
            "GET /events",
            "POST /event",
            "POST /stop",
            "POST /intiface/connect",
            "POST /intiface/disconnect"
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
        "config": cfg,
        "bridge": bridge,
        "service": service,
    }))
}

async fn config(State(state): State<HttpAppState>) -> Json<Value> {
    let cfg = state.service.config().await;
    Json(serde_json::to_value(cfg).unwrap_or_else(|_| json!({})))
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

async fn emergency_stop(State(state): State<HttpAppState>) -> impl IntoResponse {
    match state.service.emergency_stop().await {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": err.to_string() })),
        ),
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
    } else if reason.contains("Cancelled") || reason.contains("Preempted") {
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
    use crate::intiface::BridgeStatus;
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
        async fn set_target(&self, _url: String, _preferred: Option<String>) {}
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
}
