use crate::config::HapticStep;
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use buttplug::{
    ButtplugClient, ButtplugClientDevice, ButtplugClientEvent, ButtplugWebsocketClientTransport,
    connector::ButtplugRemoteClientConnector,
    device::{ClientDeviceCommandValue, ClientDeviceOutputCommand},
};
use buttplug_core::message::OutputType;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock, watch};
use tokio::time::{Duration, sleep};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BridgeStatus {
    pub connected: bool,
    pub scanning: bool,
    pub url: String,
    pub server_name: Option<String>,
    pub device_name: Option<String>,
    pub device_index: Option<u32>,
    pub devices: Vec<String>,
    pub last_error: Option<String>,
}

#[async_trait]
pub trait HapticBridge: Send + Sync {
    async fn status(&self) -> BridgeStatus;
    async fn connected(&self) -> bool;
    async fn connect(&self) -> Result<()>;
    async fn disconnect(&self) -> Result<()>;
    async fn stop_all(&self) -> Result<()>;
    async fn set_target(&self, url: String, preferred_device_name: Option<String>);
    async fn play_pattern(
        &self,
        steps: &[HapticStep],
        cancel: watch::Receiver<bool>,
    ) -> Result<bool>;
}

struct ActiveClient {
    client: Arc<ButtplugClient>,
    scanning: bool,
}

#[derive(Default)]
struct TargetConfig {
    url: String,
    preferred_device_name: Option<String>,
}

pub struct IntifaceBridge {
    target: RwLock<TargetConfig>,
    active: Mutex<Option<ActiveClient>>,
    connect_lock: Mutex<()>,
    last_error: RwLock<Option<String>>,
}

impl IntifaceBridge {
    pub fn new(url: impl Into<String>, preferred_device_name: Option<String>) -> Self {
        Self {
            target: RwLock::new(TargetConfig {
                url: url.into(),
                preferred_device_name,
            }),
            active: Mutex::new(None),
            connect_lock: Mutex::new(()),
            last_error: RwLock::new(None),
        }
    }

    fn pick_device(
        client: &ButtplugClient,
        preferred: Option<&str>,
    ) -> Option<(ButtplugClientDevice, OutputType)> {
        let devices = client.devices();
        let candidates: Vec<(ButtplugClientDevice, OutputType)> = devices
            .into_values()
            .filter_map(|dev| primary_output_type(&dev).map(|out| (dev, out)))
            .collect();

        if let Some(pref) = preferred.filter(|p| !p.trim().is_empty()) {
            let pref_lower = pref.to_lowercase();
            if let Some(found) = candidates.iter().find(|(d, _)| {
                d.name().to_lowercase().contains(&pref_lower)
                    || d.display_name()
                        .as_deref()
                        .map(|dn| dn.to_lowercase().contains(&pref_lower))
                        .unwrap_or(false)
            }) {
                return Some(found.clone());
            }
        }

        candidates.into_iter().next()
    }
}

fn primary_output_type(device: &ButtplugClientDevice) -> Option<OutputType> {
    [
        OutputType::Vibrate,
        OutputType::Oscillate,
        OutputType::Rotate,
        OutputType::Constrict,
    ]
    .into_iter()
    .find(|&output| device.output_available(output))
}

fn make_output_cmd(output_type: OutputType, intensity: f64) -> ClientDeviceOutputCommand {
    let val = ClientDeviceCommandValue::Percent(intensity.clamp(0.0, 1.0));
    match output_type {
        OutputType::Vibrate => ClientDeviceOutputCommand::Vibrate(val),
        OutputType::Oscillate => ClientDeviceOutputCommand::Oscillate(val),
        OutputType::Rotate => ClientDeviceOutputCommand::Rotate(val),
        OutputType::Constrict => ClientDeviceOutputCommand::Constrict(val),
        _ => ClientDeviceOutputCommand::Vibrate(val),
    }
}

#[async_trait]
impl HapticBridge for IntifaceBridge {
    async fn status(&self) -> BridgeStatus {
        let target = self.target.read().await.clone_pair();
        let last_error = self.last_error.read().await.clone();
        let guard = self.active.lock().await;

        if let Some(active) = guard.as_ref()
            && active.client.connected()
        {
            let devices: Vec<String> = active
                .client
                .devices()
                .values()
                .map(|d| d.display_name().clone().unwrap_or_else(|| d.name().clone()))
                .collect();
            let picked = Self::pick_device(&active.client, target.1.as_deref());
            return BridgeStatus {
                connected: true,
                scanning: active.scanning,
                url: target.0,
                server_name: active.client.server_name(),
                device_name: picked
                    .as_ref()
                    .map(|(d, _)| d.display_name().clone().unwrap_or_else(|| d.name().clone())),
                device_index: picked.as_ref().map(|(d, _)| d.index()),
                devices,
                last_error,
            };
        }

        BridgeStatus {
            connected: false,
            scanning: false,
            url: target.0,
            server_name: None,
            device_name: None,
            device_index: None,
            devices: Vec::new(),
            last_error,
        }
    }

    async fn connected(&self) -> bool {
        let guard = self.active.lock().await;
        guard
            .as_ref()
            .map(|a| a.client.connected())
            .unwrap_or(false)
    }

    async fn connect(&self) -> Result<()> {
        let _serialize = self.connect_lock.lock().await;

        {
            let guard = self.active.lock().await;
            if let Some(active) = guard.as_ref()
                && active.client.connected()
            {
                return Ok(());
            }
        }

        let (url, _) = self.target.read().await.clone_pair();
        // Validate URL upfront because ButtplugWebsocketClientTransport expects a valid ws:// or wss:// URL.
        let parsed = url::Url::parse(&url)
            .with_context(|| format!("Invalid Intiface WebSocket URL: '{url}'"))?;
        if !matches!(parsed.scheme(), "ws" | "wss") {
            bail!("Intiface URL must start with ws:// or wss:// (got '{url}')");
        }

        let transport = if parsed.scheme() == "wss" {
            ButtplugWebsocketClientTransport::new_secure_connector(&url, false)
        } else {
            ButtplugWebsocketClientTransport::new_insecure_connector(&url)
        };
        let connector =
            ButtplugRemoteClientConnector::<ButtplugWebsocketClientTransport>::new(transport);

        // Fresh ButtplugClient per connection because buttplug v11/12 consumes its request receiver on connect.
        let client = Arc::new(ButtplugClient::new("Path of Buttplug 2"));
        // Subscribe to the event stream BEFORE connecting so initial DeviceAdded / ServerDisconnect events are never missed.
        let mut events = client.event_stream();
        let connect_result =
            tokio::time::timeout(Duration::from_secs(6), client.connect(connector)).await;

        let connect_res = match connect_result {
            Ok(inner) => inner.map_err(|e| anyhow!("Intiface connection failed: {e}")),
            Err(_) => Err(anyhow!("Timed out connecting to Intiface Central at {url}")),
        };

        if let Err(err) = connect_res {
            *self.last_error.write().await = Some(err.to_string());
            return Err(err);
        }

        let scanning = client.start_scanning().await.is_ok();

        // buttplug_client handles DeviceList asynchronously on its internal event loop after
        // run_handshake() returns. Wait briefly until at least one device appears or the
        // initial scan settles so one-shot commands like `emit` never race an empty device map.
        if client.devices().is_empty() {
            let deadline = tokio::time::Instant::now() + Duration::from_millis(350);
            while client.devices().is_empty() && client.connected() {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match tokio::time::timeout(remaining.min(Duration::from_millis(30)), events.next())
                    .await
                {
                    Ok(Some(ButtplugClientEvent::DeviceAdded(_)))
                    | Ok(Some(ButtplugClientEvent::ScanningFinished))
                    | Ok(Some(ButtplugClientEvent::ServerDisconnect))
                    | Ok(None) => break,
                    Ok(Some(_)) | Err(_) => {}
                }
            }
        }

        // Drain server disconnect events in background so the broadcast channel never lags.
        tokio::spawn(async move {
            while let Some(ev) = events.next().await {
                if matches!(ev, ButtplugClientEvent::ServerDisconnect) {
                    break;
                }
            }
        });

        *self.last_error.write().await = None;
        *self.active.lock().await = Some(ActiveClient { client, scanning });
        Ok(())
    }

    async fn disconnect(&self) -> Result<()> {
        let old = self.active.lock().await.take();
        if let Some(active) = old
            && active.client.connected()
        {
            let _ = active.client.stop_all_devices().await;
            let _ = active.client.stop_scanning().await;
            let _ = active.client.disconnect().await;
        }
        Ok(())
    }

    async fn stop_all(&self) -> Result<()> {
        let client = {
            let guard = self.active.lock().await;
            guard
                .as_ref()
                .filter(|a| a.client.connected())
                .map(|a| a.client.clone())
        };
        if let Some(client) = client {
            client
                .stop_all_devices()
                .await
                .map_err(|e| anyhow!("Failed to stop devices: {e}"))?;
        }
        Ok(())
    }

    async fn set_target(&self, url: String, preferred_device_name: Option<String>) {
        let url_changed = {
            let mut guard = self.target.write().await;
            let changed = guard.url != url;
            guard.url = url;
            guard.preferred_device_name = preferred_device_name;
            changed
        };
        if url_changed {
            let _ = self.disconnect().await;
        }
    }

    async fn play_pattern(
        &self,
        steps: &[HapticStep],
        mut cancel: watch::Receiver<bool>,
    ) -> Result<bool> {
        let client = {
            let guard = self.active.lock().await;
            guard
                .as_ref()
                .filter(|a| a.client.connected())
                .map(|a| a.client.clone())
        };
        let Some(client) = client else {
            bail!("Not connected to Intiface Central.");
        };

        let (_, preferred) = self.target.read().await.clone_pair();
        let Some((device, output_type)) = Self::pick_device(&client, preferred.as_deref()) else {
            bail!("No haptic output device connected to Intiface Central.");
        };

        let mut cancelled = false;

        for (idx, step) in steps.iter().enumerate() {
            if *cancel.borrow() {
                cancelled = true;
                break;
            }

            let cmd = make_output_cmd(output_type, step.intensity);
            if let Err(err) = device.run_output(&cmd).await {
                let _ = device.stop().await;
                *self.last_error.write().await = Some(err.to_string());
                return Err(anyhow!("Device output command failed: {err}"));
            }

            if *cancel.borrow() {
                cancelled = true;
                break;
            }

            tokio::select! {
                _ = sleep(Duration::from_millis(step.duration_ms)) => {}
                res = cancel.changed() => {
                    if res.is_err() || *cancel.borrow() {
                        cancelled = true;
                        break;
                    }
                }
            }

            if idx + 1 < steps.len() {
                let _ = device.stop().await;
                if step.pause_ms > 0 {
                    if *cancel.borrow() {
                        cancelled = true;
                        break;
                    }
                    tokio::select! {
                        _ = sleep(Duration::from_millis(step.pause_ms)) => {}
                        res = cancel.changed() => {
                            if res.is_err() || *cancel.borrow() {
                                cancelled = true;
                                break;
                            }
                        }
                    }
                }
            }
        }

        let _ = device.stop().await;
        Ok(!cancelled)
    }
}

impl TargetConfig {
    fn clone_pair(&self) -> (String, Option<String>) {
        (self.url.clone(), self.preferred_device_name.clone())
    }
}

/// Background reconnect supervisor that keeps Intiface connected with exponential backoff.
pub fn spawn_reconnect_supervisor(
    bridge: Arc<dyn HapticBridge>,
    mut shutdown: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut backoff_ms = 1_000_u64;
        loop {
            if *shutdown.borrow() {
                break;
            }
            if !bridge.connected().await {
                match bridge.connect().await {
                    Ok(()) => {
                        backoff_ms = 1_000;
                    }
                    Err(_) => {
                        backoff_ms = (backoff_ms * 2).min(10_000);
                    }
                }
            } else {
                backoff_ms = 1_000;
            }

            tokio::select! {
                _ = sleep(Duration::from_millis(backoff_ms)) => {}
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::SinkExt;
    use serde_json::{Value, json};
    use tokio::net::TcpListener;
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    async fn spawn_mock_intiface_v4() -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();

        tokio::spawn(async move {
            // Accept up to 2 connections to prove reconnect works with a fresh ButtplugClient!
            for _ in 0..2 {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let cmd_tx = cmd_tx.clone();
                tokio::spawn(async move {
                    let mut ws = accept_async(stream).await.unwrap();
                    while let Some(Ok(Message::Text(text))) = ws.next().await {
                        let Ok(arr) = serde_json::from_str::<Vec<Value>>(&text) else {
                            continue;
                        };
                        let mut replies = Vec::new();
                        for msg in arr {
                            if let Some(req) = msg.get("RequestServerInfo") {
                                let id = req["Id"].as_u64().unwrap_or(1);
                                replies.push(json!({
                                    "ServerInfo": {
                                        "Id": id,
                                        "ServerName": "Mock Intiface Central v4",
                                        "ProtocolVersionMajor": 4,
                                        "ProtocolVersionMinor": 0,
                                        "MaxPingTime": 0
                                    }
                                }));
                            } else if let Some(req) = msg.get("RequestDeviceList") {
                                let id = req["Id"].as_u64().unwrap_or(2);
                                replies.push(json!({
                                    "DeviceList": {
                                        "Id": id,
                                        "Devices": {
                                            "0": {
                                                "DeviceIndex": 0,
                                                "DeviceName": "Mock Lovense Lush",
                                                "DeviceMessageTimingGap": 0,
                                                "DeviceFeatures": {
                                                    "0": {
                                                        "FeatureIndex": 0,
                                                        "FeatureDescription": "Main Vibrator",
                                                        "Output": {
                                                            "Vibrate": {
                                                                "Value": [0, 20]
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }));
                            } else if let Some(req) = msg.get("StartScanning") {
                                let id = req["Id"].as_u64().unwrap_or(3);
                                replies.push(json!({ "Ok": { "Id": id } }));
                            } else if let Some(req) = msg.get("StopScanning") {
                                let id = req["Id"].as_u64().unwrap_or(4);
                                replies.push(json!({ "Ok": { "Id": id } }));
                            } else if let Some(req) = msg.get("OutputCmd") {
                                let id = req["Id"].as_u64().unwrap_or(5);
                                let _ = cmd_tx.send(format!("OutputCmd:{}", req));
                                replies.push(json!({ "Ok": { "Id": id } }));
                            } else if let Some(req) = msg.get("StopCmd") {
                                let id = req["Id"].as_u64().unwrap_or(6);
                                let _ = cmd_tx.send("StopCmd".into());
                                replies.push(json!({ "Ok": { "Id": id } }));
                            }
                        }
                        if !replies.is_empty() {
                            let payload = serde_json::to_string(&replies).unwrap();
                            if ws.send(Message::Text(payload.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                });
            }
        });

        (format!("ws://{addr}"), cmd_rx)
    }

    #[tokio::test]
    async fn real_buttplug_v4_websocket_handshake_output_and_reconnect() {
        let (url, mut cmd_rx) = spawn_mock_intiface_v4().await;
        let bridge = IntifaceBridge::new(url, Some("Lush".into()));

        bridge.connect().await.unwrap();

        // Devices must be ready IMMEDIATELY after connect() with zero arbitrary sleep!
        let st = bridge.status().await;
        assert!(st.connected);
        assert_eq!(st.server_name.as_deref(), Some("Mock Intiface Central v4"));
        assert_eq!(st.device_name.as_deref(), Some("Mock Lovense Lush"));

        let (_tx, cancel_rx) = watch::channel(false);
        let completed = bridge
            .play_pattern(
                &[HapticStep {
                    intensity: 0.5,
                    duration_ms: 40,
                    pause_ms: 0,
                }],
                cancel_rx,
            )
            .await
            .unwrap();
        assert!(completed);

        let first_cmd = tokio::time::timeout(Duration::from_secs(1), cmd_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(first_cmd.starts_with("OutputCmd:"), "got {first_cmd}");

        // Disconnect and reconnect cleanly (verifying fresh ButtplugClient works!).
        bridge.disconnect().await.unwrap();
        assert!(!bridge.connected().await);

        bridge.connect().await.unwrap();
        assert!(bridge.connected().await);
        bridge.disconnect().await.unwrap();
    }
}
