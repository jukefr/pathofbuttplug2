use crate::config::{AppConfig, EmbeddedServerConfig, HapticStep, ServerMode};
use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use btleplug::api::{Central, CentralState, Manager as _};
use btleplug::platform::Manager as BtleManager;
use buttplug::{
    ButtplugClient, ButtplugClientDevice, ButtplugClientEvent, ButtplugWebsocketClientTransport,
    connector::ButtplugRemoteClientConnector,
    device::{ClientDeviceCommandValue, ClientDeviceOutputCommand},
};
use buttplug_core::{
    connector::{ButtplugConnector, ButtplugConnectorError, ButtplugConnectorResultFuture},
    errors::{ButtplugError, ButtplugMessageError},
    message::{ButtplugClientMessageV4, ButtplugServerMessageV4, OutputType},
};
use buttplug_server::{
    ButtplugServer, ButtplugServerBuilder, device::ServerDeviceManagerBuilder,
    message::ButtplugServerMessageVariant,
};
use buttplug_server_device_config::{SimulatedDeviceConfigEntry, load_protocol_configs};
use buttplug_server_hwmgr_btleplug::BtlePlugCommunicationManagerBuilder;
use buttplug_server_hwmgr_websocket::WebsocketServerDeviceCommunicationManagerBuilder;
// Keep the direct Linux `dbus` dependency (which activates `dbus/vendored` for static musl builds)
// referenced so `cargo::unused_dependencies` stays clean.
#[cfg(target_os = "linux")]
use dbus as _;
use futures_util::StreamExt;
use futures_util::future::{self, BoxFuture, FutureExt};
use serde::{Deserialize, Serialize};
use std::pin::pin;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use tokio::sync::{Mutex, RwLock, mpsc, watch};
use tokio::time::{Duration, sleep};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeDeviceInfo {
    pub index: u32,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub outputs: Vec<String>,
    pub selected: bool,
}

impl BridgeDeviceInfo {
    pub fn effective_name(&self) -> &str {
        self.display_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.name)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BridgeStatus {
    #[serde(default)]
    pub mode: ServerMode,
    pub connected: bool,
    pub scanning: bool,
    pub url: String,
    pub server_name: Option<String>,
    pub device_name: Option<String>,
    pub device_index: Option<u32>,
    pub devices: Vec<String>,
    #[serde(default)]
    pub device_details: Vec<BridgeDeviceInfo>,
    #[serde(default)]
    pub enabled_transports: Vec<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeTarget {
    pub mode: ServerMode,
    pub url: String,
    pub preferred_device_name: Option<String>,
    pub embedded: EmbeddedServerConfig,
}

impl Default for BridgeTarget {
    fn default() -> Self {
        Self::from_config(&AppConfig::default())
    }
}

impl BridgeTarget {
    pub fn from_config(config: &AppConfig) -> Self {
        Self {
            mode: config.server_mode,
            url: config.intiface_url.clone(),
            preferred_device_name: config.device_name.clone(),
            embedded: config.embedded.clone(),
        }
    }

    #[cfg(test)]
    pub fn external(url: impl Into<String>, preferred_device_name: Option<String>) -> Self {
        Self {
            mode: ServerMode::External,
            url: url.into(),
            preferred_device_name,
            embedded: EmbeddedServerConfig::default(),
        }
    }

    fn requires_reconnect(&self, other: &Self) -> bool {
        if self.mode != other.mode {
            return true;
        }
        match self.mode {
            ServerMode::External => self.url != other.url,
            ServerMode::Embedded => self.embedded != other.embedded,
        }
    }

    fn display_endpoint(&self) -> String {
        match self.mode {
            ServerMode::External => self.url.clone(),
            ServerMode::Embedded => {
                let transports = self.embedded.enabled_transports();
                if transports.is_empty() {
                    "embedded://none".to_string()
                } else {
                    format!("embedded://{}", transports.join("+"))
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BluetoothAdapterProbe {
    pub available: bool,
    pub adapters: Vec<String>,
    pub note: String,
}

fn summarize_bluetooth_adapters(entries: Vec<(String, CentralState)>) -> BluetoothAdapterProbe {
    if entries.is_empty() {
        return BluetoothAdapterProbe {
            available: false,
            adapters: Vec::new(),
            note: if cfg!(target_os = "linux") {
                "No Bluetooth LE adapter found. Ensure Bluetooth hardware is enabled and BlueZ (`bluetoothd`) is running.".to_string()
            } else {
                "No Bluetooth LE adapter found. Ensure Bluetooth is turned on in Windows Settings."
                    .to_string()
            },
        };
    }

    let mut adapters = Vec::with_capacity(entries.len());
    let mut usable_count = 0usize;
    let mut powered_off_count = 0usize;

    for (info, state) in entries {
        let label = match state {
            CentralState::PoweredOn => {
                usable_count += 1;
                "powered on"
            }
            CentralState::PoweredOff => {
                powered_off_count += 1;
                "powered off"
            }
            CentralState::Unknown => {
                usable_count += 1;
                "state unknown"
            }
        };
        adapters.push(format!("{info} ({label})"));
    }

    if usable_count == 0 && powered_off_count > 0 {
        return BluetoothAdapterProbe {
            available: false,
            adapters,
            note: if cfg!(target_os = "linux") {
                "Bluetooth LE adapter found, but powered OFF. Turn Bluetooth on (e.g. `bluetoothctl power on`).".to_string()
            } else {
                "Bluetooth LE adapter found, but powered OFF. Turn Bluetooth on in Windows Settings."
                    .to_string()
            },
        };
    }

    BluetoothAdapterProbe {
        available: true,
        note: format!(
            "{usable_count} Bluetooth LE adapter(s) ready. Power on your toy (blinking LED) — do NOT pair in OS Bluetooth settings."
        ),
        adapters,
    }
}

/// Probe local Bluetooth LE adapter availability using `btleplug` (BlueZ on Linux, WinRT on Windows).
/// Never panics or hangs; returns an actionable diagnostic note if Bluetooth is unavailable.
pub async fn probe_bluetooth_adapters() -> BluetoothAdapterProbe {
    let probe = tokio::time::timeout(Duration::from_secs(3), async {
        let manager = BtleManager::new().await?;
        let adapters = manager.adapters().await?;
        let mut entries = Vec::with_capacity(adapters.len());
        for adapter in adapters {
            let info = adapter
                .adapter_info()
                .await
                .unwrap_or_else(|_| "Bluetooth Adapter".to_string());
            let state = adapter
                .adapter_state()
                .await
                .unwrap_or(CentralState::Unknown);
            entries.push((info, state));
        }
        Ok::<Vec<(String, CentralState)>, btleplug::Error>(entries)
    })
    .await;

    match probe {
        Ok(Ok(entries)) => summarize_bluetooth_adapters(entries),
        Ok(Err(err)) => BluetoothAdapterProbe {
            available: false,
            adapters: Vec::new(),
            note: if cfg!(target_os = "linux") {
                format!(
                    "Bluetooth LE unavailable ({err}). Ensure BlueZ (`bluetoothd`) and D-Bus system bus are running."
                )
            } else {
                format!(
                    "Bluetooth LE unavailable ({err}). Ensure Bluetooth is enabled in Windows Settings."
                )
            },
        },
        Err(_) => BluetoothAdapterProbe {
            available: false,
            adapters: Vec::new(),
            note: "Timed out probing Bluetooth LE adapter.".to_string(),
        },
    }
}

#[async_trait]
pub trait HapticBridge: Send + Sync {
    async fn status(&self) -> BridgeStatus;
    async fn connected(&self) -> bool;
    async fn connect(&self) -> Result<()>;
    async fn disconnect(&self) -> Result<()>;
    async fn stop_all(&self) -> Result<()>;
    async fn start_scanning(&self) -> Result<()>;
    async fn stop_scanning(&self) -> Result<()>;
    async fn set_target(&self, target: BridgeTarget);
    async fn play_pattern(
        &self,
        steps: &[HapticStep],
        cancel: watch::Receiver<bool>,
    ) -> Result<bool>;
}

/// Wait up to `timeout` for at least one compatible haptic device to appear on `bridge`.
pub async fn wait_for_bridge_device(
    bridge: &dyn HapticBridge,
    timeout: Duration,
) -> Option<BridgeDeviceInfo> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let st = bridge.status().await;
        if let Some(selected) = st.device_details.iter().find(|d| d.selected).cloned() {
            return Some(selected);
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return None;
        }
        sleep(Duration::from_millis(120).min(deadline - now)).await;
    }
}

/// In-process Buttplug v4 connector that retains a handle to the underlying `ButtplugServer`
/// so teardown can deterministically stop scanning, zero all outputs, and join server tasks.
struct OwnedInProcessConnector {
    server: Arc<ButtplugServer>,
    server_outbound_sender: mpsc::Sender<ButtplugServerMessageV4>,
    connected: Arc<AtomicBool>,
}

impl OwnedInProcessConnector {
    fn new(server: Arc<ButtplugServer>) -> Self {
        let (server_outbound_sender, _) = mpsc::channel(256);
        Self {
            server,
            server_outbound_sender,
            connected: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl ButtplugConnector<ButtplugClientMessageV4, ButtplugServerMessageV4>
    for OwnedInProcessConnector
{
    fn connect(
        &mut self,
        message_sender: mpsc::Sender<ButtplugServerMessageV4>,
    ) -> BoxFuture<'static, Result<(), ButtplugConnectorError>> {
        if self.connected.load(Ordering::Relaxed) {
            return ButtplugConnectorError::ConnectorAlreadyConnected.into();
        }
        let connected = self.connected.clone();
        let send = message_sender.clone();
        self.server_outbound_sender = message_sender;
        let server_recv = self.server.server_version_event_stream();
        async move {
            tokio::spawn(async move {
                let mut stream = pin!(server_recv);
                while let Some(event) = stream.next().await {
                    if send.send(event).await.is_err() {
                        break;
                    }
                }
            });
            connected.store(true, Ordering::Relaxed);
            Ok(())
        }
        .boxed()
    }

    fn disconnect(&self) -> ButtplugConnectorResultFuture {
        if self.connected.swap(false, Ordering::Relaxed) {
            future::ready(Ok(())).boxed()
        } else {
            ButtplugConnectorError::ConnectorNotConnected.into()
        }
    }

    fn send(&self, msg: ButtplugClientMessageV4) -> ButtplugConnectorResultFuture {
        if !self.connected.load(Ordering::Relaxed) {
            return ButtplugConnectorError::ConnectorNotConnected.into();
        }
        let output_fut = self.server.parse_message(msg.into());
        let sender = self.server_outbound_sender.clone();
        async move {
            let output = match output_fut.await {
                Ok(ButtplugServerMessageVariant::V4(msg))
                | Err(ButtplugServerMessageVariant::V4(msg)) => msg,
                Ok(_) | Err(_) => ButtplugServerMessageV4::Error(
                    ButtplugError::from(ButtplugMessageError::MessageConversionError(
                        "In-process connector encountered unexpected spec version.".to_owned(),
                    ))
                    .into(),
                ),
            };
            sender
                .send(output)
                .await
                .map_err(|_| ButtplugConnectorError::ConnectorNotConnected)
        }
        .boxed()
    }
}

struct ActiveClient {
    mode: ServerMode,
    endpoint: String,
    enabled_transports: Vec<String>,
    client: Arc<ButtplugClient>,
    scanning: Arc<AtomicBool>,
    embedded_server: Option<Arc<ButtplugServer>>,
}

pub struct IntifaceBridge {
    target: RwLock<BridgeTarget>,
    active: Mutex<Option<ActiveClient>>,
    connect_lock: Mutex<()>,
    disconnect_epoch: AtomicU64,
    last_error: RwLock<Option<String>>,
}

impl IntifaceBridge {
    #[cfg(test)]
    pub fn new(url: impl Into<String>, preferred_device_name: Option<String>) -> Self {
        Self::from_target(BridgeTarget::external(url, preferred_device_name))
    }

    pub fn new_from_config(config: &AppConfig) -> Self {
        Self::from_target(BridgeTarget::from_config(config))
    }

    pub fn from_target(target: BridgeTarget) -> Self {
        Self {
            target: RwLock::new(target),
            active: Mutex::new(None),
            connect_lock: Mutex::new(()),
            disconnect_epoch: AtomicU64::new(0),
            last_error: RwLock::new(None),
        }
    }

    fn sorted_devices(client: &ButtplugClient) -> Vec<ButtplugClientDevice> {
        let mut devs: Vec<ButtplugClientDevice> = client.devices().into_values().collect();
        devs.sort_by_key(|d| d.index());
        devs
    }

    fn pick_device(
        client: &ButtplugClient,
        preferred: Option<&str>,
    ) -> Option<(ButtplugClientDevice, OutputType)> {
        let candidates: Vec<(ButtplugClientDevice, OutputType)> = Self::sorted_devices(client)
            .into_iter()
            .filter_map(|dev| primary_output_type(&dev).map(|out| (dev, out)))
            .collect();

        if let Some(pref) = preferred.filter(|p| !p.trim().is_empty()) {
            let pref_lower = pref.trim().to_lowercase();
            // Prefer exact case-insensitive match before falling back to substring matching
            // so e.g. "Lovense Lush" never picks "Lovense Lush 3" over "Lovense Lush".
            if let Some(exact) = candidates.iter().find(|(d, _)| {
                d.name().to_lowercase() == pref_lower
                    || d.display_name()
                        .as_deref()
                        .map(|dn| dn.to_lowercase() == pref_lower)
                        .unwrap_or(false)
            }) {
                return Some(exact.clone());
            }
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

    fn load_embedded_dcm_builder(
        embedded: &EmbeddedServerConfig,
    ) -> Result<buttplug_server_device_config::DeviceConfigurationManagerBuilder> {
        let base_cfg_str = match &embedded.device_config_path {
            Some(path) => Some(std::fs::read_to_string(path).with_context(|| {
                format!(
                    "Failed to read custom Buttplug device config at {}",
                    path.display()
                )
            })?),
            None => None,
        };
        let user_cfg_str = match &embedded.user_device_config_path {
            Some(path) => Some(std::fs::read_to_string(path).with_context(|| {
                format!(
                    "Failed to read custom Buttplug user device config at {}",
                    path.display()
                )
            })?),
            None => None,
        };

        load_protocol_configs(&base_cfg_str, &user_cfg_str, false)
            .map_err(|e| anyhow!("Failed to load Buttplug device configuration: {e}"))
    }

    fn build_embedded_server(embedded: &EmbeddedServerConfig) -> Result<Arc<ButtplugServer>> {
        if !embedded.has_any_transport() {
            bail!(
                "Built-in Buttplug server has no transports enabled. Enable Bluetooth LE, WebSocket devices, or Simulated device."
            );
        }

        let mut dcm_builder = Self::load_embedded_dcm_builder(embedded)?;

        if embedded.simulated_device {
            dcm_builder.add_simulated_devices(vec![SimulatedDeviceConfigEntry::new(
                "simulated-1vibe",
                Some("Simulated Vibrator".to_string()),
            )]);
        }

        let dcm = dcm_builder
            .finish()
            .map_err(|e| anyhow!("Failed to finalize Buttplug device configuration: {e}"))?;

        let mut dm_builder = ServerDeviceManagerBuilder::new(dcm);

        if embedded.bluetooth_le {
            let mut btle_builder = BtlePlugCommunicationManagerBuilder::default();
            btle_builder.requires_keepalive(false);
            dm_builder.comm_manager(btle_builder);
        }

        if embedded.websocket_devices {
            let ws_builder = WebsocketServerDeviceCommunicationManagerBuilder::default()
                .listen_on_all_interfaces(embedded.websocket_listen_all)
                .server_port(embedded.device_websocket_port);
            dm_builder.comm_manager(ws_builder);
        }

        if embedded.simulated_device {
            dm_builder.add_simulated_devices_if_configured();
        }

        let device_manager = dm_builder
            .finish()
            .map_err(|e| anyhow!("Failed to initialize built-in Buttplug device manager: {e}"))?;

        let mut server_builder = ButtplugServerBuilder::new(device_manager);
        server_builder.name("Path of Buttplug 2 (Built-in Server)");
        let server = server_builder
            .finish()
            .map_err(|e| anyhow!("Failed to start built-in Buttplug server: {e}"))?;

        Ok(Arc::new(server))
    }

    async fn connect_external(
        url: &str,
    ) -> Result<(
        Arc<ButtplugClient>,
        std::pin::Pin<Box<dyn futures_util::Stream<Item = ButtplugClientEvent> + Send>>,
    )> {
        // Validate URL upfront because ButtplugWebsocketClientTransport expects a valid ws:// or wss:// URL.
        let parsed = url::Url::parse(url)
            .with_context(|| format!("Invalid Intiface WebSocket URL: '{url}'"))?;
        if !matches!(parsed.scheme(), "ws" | "wss") {
            bail!("Intiface URL must start with ws:// or wss:// (got '{url}')");
        }

        let transport = if parsed.scheme() == "wss" {
            ButtplugWebsocketClientTransport::new_secure_connector(url, false)
        } else {
            ButtplugWebsocketClientTransport::new_insecure_connector(url)
        };
        let connector =
            ButtplugRemoteClientConnector::<ButtplugWebsocketClientTransport>::new(transport);

        // Fresh ButtplugClient per connection because buttplug v11/12 consumes its request receiver on connect.
        let client = Arc::new(ButtplugClient::new("Path of Buttplug 2"));
        // Subscribe to the event stream BEFORE connecting so initial DeviceAdded / ServerDisconnect events are never missed.
        let events = Box::pin(client.event_stream());
        let connect_result =
            tokio::time::timeout(Duration::from_secs(6), client.connect(connector)).await;

        match connect_result {
            Ok(Ok(())) => Ok((client, events)),
            Ok(Err(e)) => Err(anyhow!("Intiface connection failed: {e}")),
            Err(_) => Err(anyhow!("Timed out connecting to Intiface Central at {url}")),
        }
    }

    async fn connect_embedded(
        embedded: &EmbeddedServerConfig,
    ) -> Result<(
        Arc<ButtplugClient>,
        Arc<ButtplugServer>,
        std::pin::Pin<Box<dyn futures_util::Stream<Item = ButtplugClientEvent> + Send>>,
    )> {
        let server = Self::build_embedded_server(embedded)?;
        let connector = OwnedInProcessConnector::new(server.clone());
        let client = Arc::new(ButtplugClient::new("Path of Buttplug 2"));
        let events = Box::pin(client.event_stream());

        let connect_result =
            tokio::time::timeout(Duration::from_secs(6), client.connect(connector)).await;
        match connect_result {
            Ok(Ok(())) => Ok((client, server, events)),
            Ok(Err(e)) => {
                let _ = tokio::time::timeout(Duration::from_secs(2), server.shutdown()).await;
                Err(anyhow!("Built-in Buttplug server handshake failed: {e}"))
            }
            Err(_) => {
                let _ = tokio::time::timeout(Duration::from_secs(2), server.shutdown()).await;
                Err(anyhow!("Timed out starting built-in Buttplug server"))
            }
        }
    }
}

/// Validate any configured custom Buttplug v5 base/user device-config JSON files before saving.
pub fn validate_embedded_device_configs(embedded: &EmbeddedServerConfig) -> Result<()> {
    let mut dcm_builder = IntifaceBridge::load_embedded_dcm_builder(embedded)?;
    dcm_builder
        .finish()
        .map_err(|e| anyhow!("Failed to finalize Buttplug device configuration: {e}"))?;
    Ok(())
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

fn supported_output_labels(device: &ButtplugClientDevice) -> Vec<String> {
    [
        (OutputType::Vibrate, "Vibrate"),
        (OutputType::Oscillate, "Oscillate"),
        (OutputType::Rotate, "Rotate"),
        (OutputType::Constrict, "Constrict"),
        (OutputType::Spray, "Spray"),
        (OutputType::Temperature, "Temp"),
        (OutputType::Led, "LED"),
        (OutputType::HwPositionWithDuration, "Linear"),
    ]
    .into_iter()
    .filter(|(out, _)| device.output_available(*out))
    .map(|(_, label)| label.to_string())
    .collect()
}

fn make_output_cmd(output_type: OutputType, intensity: f64) -> ClientDeviceOutputCommand {
    let safe = if intensity.is_finite() {
        intensity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let val = ClientDeviceCommandValue::Percent(safe);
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
        let target = self.target.read().await.clone();
        let last_error = self.last_error.read().await.clone();
        let guard = self.active.lock().await;
        let enabled_transports = match target.mode {
            ServerMode::External => vec!["websocket-client".to_string()],
            ServerMode::Embedded => target.embedded.enabled_transports(),
        };

        if let Some(active) = guard.as_ref()
            && active.client.connected()
        {
            let sorted = Self::sorted_devices(&active.client);
            let picked = Self::pick_device(&active.client, target.preferred_device_name.as_deref());
            let selected_idx = picked.as_ref().map(|(d, _)| d.index());
            let device_details: Vec<BridgeDeviceInfo> = sorted
                .iter()
                .map(|d| BridgeDeviceInfo {
                    index: d.index(),
                    name: d.name().clone(),
                    display_name: d.display_name().clone(),
                    outputs: supported_output_labels(d),
                    selected: selected_idx == Some(d.index()),
                })
                .collect();
            let devices: Vec<String> = device_details
                .iter()
                .map(|d| d.effective_name().to_string())
                .collect();

            return BridgeStatus {
                mode: active.mode,
                connected: true,
                scanning: active.scanning.load(Ordering::Relaxed),
                url: active.endpoint.clone(),
                server_name: active.client.server_name(),
                device_name: picked
                    .as_ref()
                    .map(|(d, _)| d.display_name().clone().unwrap_or_else(|| d.name().clone())),
                device_index: selected_idx,
                devices,
                device_details,
                enabled_transports: active.enabled_transports.clone(),
                last_error,
            };
        }

        BridgeStatus {
            mode: target.mode,
            connected: false,
            scanning: false,
            url: target.display_endpoint(),
            server_name: None,
            device_name: None,
            device_index: None,
            devices: Vec::new(),
            device_details: Vec::new(),
            enabled_transports,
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

        for _attempt in 0..3 {
            {
                let guard = self.active.lock().await;
                if let Some(active) = guard.as_ref()
                    && active.client.connected()
                {
                    return Ok(());
                }
            }

            // Clean up any stale disconnected embedded server handle before reconnecting.
            if let Some(stale) = self.active.lock().await.take()
                && let Some(server) = stale.embedded_server
            {
                let _ = tokio::time::timeout(Duration::from_secs(2), server.shutdown()).await;
            }

            let start_epoch = self.disconnect_epoch.load(Ordering::SeqCst);
            let target = self.target.read().await.clone();

            let (client, embedded_server, mut events): (
                Arc<ButtplugClient>,
                Option<Arc<ButtplugServer>>,
                std::pin::Pin<Box<dyn futures_util::Stream<Item = ButtplugClientEvent> + Send>>,
            ) = match target.mode {
                ServerMode::External => match Self::connect_external(&target.url).await {
                    Ok((client, events)) => (client, None, events),
                    Err(err) => {
                        let latest = self.target.read().await.clone();
                        if target.requires_reconnect(&latest) {
                            continue;
                        }
                        if self.disconnect_epoch.load(Ordering::SeqCst) != start_epoch {
                            bail!("Connection cancelled by disconnect");
                        }
                        *self.last_error.write().await = Some(err.to_string());
                        return Err(err);
                    }
                },
                ServerMode::Embedded => match Self::connect_embedded(&target.embedded).await {
                    Ok((client, server, events)) => (client, Some(server), events),
                    Err(err) => {
                        let latest = self.target.read().await.clone();
                        if target.requires_reconnect(&latest) {
                            continue;
                        }
                        if self.disconnect_epoch.load(Ordering::SeqCst) != start_epoch {
                            bail!("Connection cancelled by disconnect");
                        }
                        *self.last_error.write().await = Some(err.to_string());
                        return Err(err);
                    }
                },
            };

            // If `set_target()` switched modes/URL/transports or `disconnect()` ran while we were
            // connecting, discard this stale connection immediately!
            let target_changed = target.requires_reconnect(&*self.target.read().await);
            let disconnected = self.disconnect_epoch.load(Ordering::SeqCst) != start_epoch;
            if target_changed || disconnected {
                let _ = client.stop_all_devices().await;
                let _ = client.disconnect().await;
                if let Some(server) = embedded_server {
                    let _ = tokio::time::timeout(Duration::from_secs(2), server.disconnect()).await;
                    let _ = tokio::time::timeout(Duration::from_secs(2), server.shutdown()).await;
                }
                if target_changed {
                    continue;
                }
                bail!("Connection cancelled by disconnect");
            }

            let scan_error = match client.start_scanning().await {
                Ok(()) => None,
                Err(err) => Some(format!("Connected, but device scan failed: {err}")),
            };
            let scanning = Arc::new(AtomicBool::new(scan_error.is_none()));

            // buttplug_client handles DeviceList asynchronously on its internal event loop after
            // run_handshake() returns. Wait briefly until at least one device appears or the
            // initial scan settles so fast devices (external servers / simulated devices) never race.
            if client.devices().is_empty() {
                let deadline = tokio::time::Instant::now() + Duration::from_millis(350);
                while client.devices().is_empty() && client.connected() {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match tokio::time::timeout(
                        remaining.min(Duration::from_millis(30)),
                        events.next(),
                    )
                    .await
                    {
                        Ok(Some(ButtplugClientEvent::DeviceAdded(_))) => break,
                        Ok(Some(ButtplugClientEvent::ScanningFinished)) => {
                            scanning.store(false, Ordering::Relaxed);
                            break;
                        }
                        Ok(Some(ButtplugClientEvent::ServerDisconnect)) | Ok(None) => {
                            scanning.store(false, Ordering::Relaxed);
                            break;
                        }
                        Ok(Some(_)) | Err(_) => {}
                    }
                }
            }

            // Linearize the final target/disconnect check with installing `active` under `self.active`
            // so a concurrent `set_target()` or `disconnect()` can never race and leak a connection.
            let enabled_transports = match target.mode {
                ServerMode::External => vec!["websocket-client".to_string()],
                ServerMode::Embedded => target.embedded.enabled_transports(),
            };
            {
                let mut active_guard = self.active.lock().await;
                let target_changed = target.requires_reconnect(&*self.target.read().await);
                let disconnected = self.disconnect_epoch.load(Ordering::SeqCst) != start_epoch;
                if target_changed || disconnected {
                    drop(active_guard);
                    let _ = client.stop_all_devices().await;
                    let _ = client.stop_scanning().await;
                    let _ = client.disconnect().await;
                    if let Some(server) = embedded_server {
                        let _ =
                            tokio::time::timeout(Duration::from_secs(2), server.disconnect()).await;
                        let _ =
                            tokio::time::timeout(Duration::from_secs(2), server.shutdown()).await;
                    }
                    if target_changed {
                        continue;
                    }
                    bail!("Connection cancelled by disconnect");
                }
                *active_guard = Some(ActiveClient {
                    mode: target.mode,
                    endpoint: target.display_endpoint(),
                    enabled_transports,
                    client,
                    scanning: scanning.clone(),
                    embedded_server,
                });
            }

            // Drain server/device events in background so the broadcast channel never lags and
            // scanning status stays accurate.
            let scanning_bg = scanning;
            tokio::spawn(async move {
                while let Some(ev) = events.next().await {
                    match ev {
                        ButtplugClientEvent::ScanningFinished => {
                            scanning_bg.store(false, Ordering::Relaxed);
                        }
                        ButtplugClientEvent::ServerDisconnect => {
                            scanning_bg.store(false, Ordering::Relaxed);
                            break;
                        }
                        _ => {}
                    }
                }
            });

            *self.last_error.write().await = scan_error;
            return Ok(());
        }

        bail!("Haptic server target kept changing during connection attempt; please retry.")
    }

    async fn disconnect(&self) -> Result<()> {
        let old = {
            let mut guard = self.active.lock().await;
            self.disconnect_epoch.fetch_add(1, Ordering::SeqCst);
            guard.take()
        };
        if let Some(active) = old {
            active.scanning.store(false, Ordering::Relaxed);
            if active.client.connected() {
                let _ = active.client.stop_all_devices().await;
                let _ = active.client.stop_scanning().await;
                let _ = active.client.disconnect().await;
            }
            if let Some(server) = active.embedded_server {
                let _ = tokio::time::timeout(Duration::from_secs(2), server.disconnect()).await;
                let _ = tokio::time::timeout(Duration::from_secs(3), server.shutdown()).await;
            }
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

    async fn start_scanning(&self) -> Result<()> {
        if !self.connected().await {
            self.connect().await?;
        }
        let (client, scanning) = {
            let guard = self.active.lock().await;
            let Some(active) = guard.as_ref().filter(|a| a.client.connected()) else {
                bail!("Not connected to haptic server.");
            };
            (active.client.clone(), active.scanning.clone())
        };

        // Restart scanning if already active so btleplug clears its tried_addresses cache and
        // immediately picks up toys turned on after the previous scan started.
        if scanning.load(Ordering::Relaxed) {
            let _ = client.stop_scanning().await;
            sleep(Duration::from_millis(80)).await;
        }
        client
            .start_scanning()
            .await
            .map_err(|e| anyhow!("Failed to start device scan: {e}"))?;
        scanning.store(true, Ordering::Relaxed);
        Ok(())
    }

    async fn stop_scanning(&self) -> Result<()> {
        let (client, scanning) = {
            let guard = self.active.lock().await;
            let Some(active) = guard.as_ref().filter(|a| a.client.connected()) else {
                return Ok(());
            };
            (active.client.clone(), active.scanning.clone())
        };
        let _ = client.stop_scanning().await;
        scanning.store(false, Ordering::Relaxed);
        Ok(())
    }

    async fn set_target(&self, new_target: BridgeTarget) {
        let reconnect_needed = {
            let mut guard = self.target.write().await;
            let changed = guard.requires_reconnect(&new_target);
            *guard = new_target;
            changed
        };
        if reconnect_needed {
            *self.last_error.write().await = None;
            let _ = self.disconnect().await;
        }
    }

    async fn play_pattern(
        &self,
        steps: &[HapticStep],
        mut cancel: watch::Receiver<bool>,
    ) -> Result<bool> {
        let (client, mode) = {
            let guard = self.active.lock().await;
            match guard.as_ref().filter(|a| a.client.connected()) {
                Some(a) => (a.client.clone(), a.mode),
                None => {
                    let target_mode = self.target.read().await.mode;
                    match target_mode {
                        ServerMode::Embedded => bail!("Built-in Buttplug server is not running."),
                        ServerMode::External => bail!("Not connected to Intiface Central."),
                    }
                }
            }
        };

        let preferred = self.target.read().await.preferred_device_name.clone();
        let Some((device, output_type)) = Self::pick_device(&client, preferred.as_deref()) else {
            match mode {
                ServerMode::Embedded => {
                    bail!(
                        "No haptic device paired with built-in server. Press [d] or run `pathofbuttplug2 pair` to scan."
                    )
                }
                ServerMode::External => {
                    bail!("No haptic output device connected to Intiface Central.")
                }
            }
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

            if idx + 1 < steps.len() && step.pause_ms > 0 {
                let _ = device.stop().await;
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

        let _ = device.stop().await;
        Ok(!cancelled)
    }
}

/// Background reconnect supervisor that keeps the haptic server (external or built-in) connected
/// with exponential backoff.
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
        assert_eq!(st.mode, ServerMode::External);
        assert_eq!(st.server_name.as_deref(), Some("Mock Intiface Central v4"));
        assert_eq!(st.device_name.as_deref(), Some("Mock Lovense Lush"));
        assert_eq!(st.device_details.len(), 1);
        assert!(st.device_details[0].selected);
        assert!(st.device_details[0].outputs.iter().any(|o| o == "Vibrate"));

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

    #[tokio::test]
    async fn embedded_buttplug_server_discovers_simulated_device_plays_and_shuts_down() {
        let target = BridgeTarget {
            mode: ServerMode::Embedded,
            url: "ws://127.0.0.1:12345".into(),
            preferred_device_name: None,
            embedded: EmbeddedServerConfig {
                bluetooth_le: false,
                websocket_devices: false,
                simulated_device: true,
                ..Default::default()
            },
        };
        let bridge = IntifaceBridge::from_target(target);
        bridge.connect().await.unwrap();

        let dev = wait_for_bridge_device(&bridge, Duration::from_secs(3))
            .await
            .expect("simulated device should appear after scan");
        assert!(dev.effective_name().contains("Simulated"));
        assert!(dev.outputs.iter().any(|o| o == "Vibrate"));

        let st = bridge.status().await;
        assert!(st.connected);
        assert_eq!(st.mode, ServerMode::Embedded);
        assert_eq!(
            st.server_name.as_deref(),
            Some("Path of Buttplug 2 (Built-in Server)")
        );
        assert_eq!(st.device_details.len(), 1);
        assert!(st.device_details[0].selected);

        let (_tx, cancel_rx) = watch::channel(false);
        let completed = bridge
            .play_pattern(
                &[HapticStep {
                    intensity: 0.4,
                    duration_ms: 35,
                    pause_ms: 0,
                }],
                cancel_rx,
            )
            .await
            .unwrap();
        assert!(completed);

        // Changing preferred_device_name alone must NOT drop the embedded server connection.
        bridge
            .set_target(BridgeTarget {
                mode: ServerMode::Embedded,
                url: "ws://127.0.0.1:12345".into(),
                preferred_device_name: Some("Simulated".into()),
                embedded: EmbeddedServerConfig {
                    bluetooth_le: false,
                    websocket_devices: false,
                    simulated_device: true,
                    ..Default::default()
                },
            })
            .await;
        assert!(bridge.connected().await);

        // Explicit rescan and stop_all must succeed without error.
        bridge.start_scanning().await.unwrap();
        bridge.stop_scanning().await.unwrap();
        bridge.stop_all().await.unwrap();

        // Clean shutdown must disconnect cleanly.
        bridge.disconnect().await.unwrap();
        assert!(!bridge.connected().await);
    }

    #[tokio::test]
    async fn embedded_server_rejects_empty_transports_and_switches_modes_cleanly() {
        let empty = BridgeTarget {
            mode: ServerMode::Embedded,
            url: "ws://127.0.0.1:12345".into(),
            preferred_device_name: None,
            embedded: EmbeddedServerConfig {
                bluetooth_le: false,
                websocket_devices: false,
                simulated_device: false,
                ..Default::default()
            },
        };
        let bridge = IntifaceBridge::from_target(empty);
        let err = bridge.connect().await.unwrap_err();
        assert!(err.to_string().contains("no transports enabled"));

        // Switch from Embedded to External mock server live.
        let (url, _cmd_rx) = spawn_mock_intiface_v4().await;
        bridge.set_target(BridgeTarget::external(url, None)).await;
        bridge.connect().await.unwrap();
        let st = bridge.status().await;
        assert!(st.connected);
        assert_eq!(st.mode, ServerMode::External);

        // Switching back to Embedded (with simulated device) automatically disconnects external.
        bridge
            .set_target(BridgeTarget {
                mode: ServerMode::Embedded,
                url: "ws://127.0.0.1:12345".into(),
                preferred_device_name: None,
                embedded: EmbeddedServerConfig {
                    bluetooth_le: false,
                    websocket_devices: false,
                    simulated_device: true,
                    ..Default::default()
                },
            })
            .await;
        assert!(!bridge.connected().await);
        bridge.connect().await.unwrap();
        assert_eq!(bridge.status().await.mode, ServerMode::Embedded);
        bridge.disconnect().await.unwrap();
    }

    #[test]
    fn official_buttplug_device_database_loads_real_protocols() {
        let dcm = load_protocol_configs(&None, &None, false)
            .expect("built-in device config JSON should parse")
            .finish()
            .expect("device config manager should build");
        assert!(
            !dcm.base_device_definitions().is_empty(),
            "built-in Buttplug database must include real device definitions"
        );
    }

    #[test]
    fn bluetooth_adapter_summary_marks_all_powered_off_as_unavailable() {
        let off = summarize_bluetooth_adapters(vec![("hci0".into(), CentralState::PoweredOff)]);
        assert!(!off.available);
        assert!(off.note.contains("powered OFF"));
        assert_eq!(off.adapters, vec!["hci0 (powered off)"]);

        let mixed = summarize_bluetooth_adapters(vec![
            ("hci0".into(), CentralState::PoweredOff),
            ("hci1".into(), CentralState::PoweredOn),
        ]);
        assert!(mixed.available);
        assert!(mixed.note.contains("1 Bluetooth LE adapter(s) ready"));

        let none = summarize_bluetooth_adapters(Vec::new());
        assert!(!none.available);
        assert!(none.note.contains("No Bluetooth LE adapter found"));
    }

    #[test]
    fn embedded_device_config_validation_rejects_bad_json_and_accepts_valid_v5_user_config() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{ not valid json").unwrap();
        let bad_cfg = EmbeddedServerConfig {
            device_config_path: Some(bad),
            ..Default::default()
        };
        assert!(validate_embedded_device_configs(&bad_cfg).is_err());

        let wrong_ver = dir.path().join("wrong_ver.json");
        std::fs::write(&wrong_ver, r#"{"version":{"major":99,"minor":0}}"#).unwrap();
        let wrong_cfg = EmbeddedServerConfig {
            device_config_path: Some(wrong_ver),
            ..Default::default()
        };
        assert!(validate_embedded_device_configs(&wrong_cfg).is_err());

        let valid_user = dir.path().join("user_v5.json");
        std::fs::write(
            &valid_user,
            r#"{
              "version": { "major": 5, "minor": 0 },
              "user_configs": {
                "simulated_devices": [
                  { "identifier": "simulated-1vibe", "address": "sim-test-1", "display_name": "Custom Sim Toy" }
                ]
              }
            }"#,
        )
        .unwrap();
        let valid_cfg = EmbeddedServerConfig {
            user_device_config_path: Some(valid_user),
            ..Default::default()
        };
        validate_embedded_device_configs(&valid_cfg).unwrap();
    }

    #[tokio::test]
    async fn concurrent_set_target_during_slow_connect_never_installs_stale_mode() {
        // Start a TCP listener that accepts connections and intentionally stalls the WebSocket
        // handshake so `connect_external()` is mid-flight when `set_target(Embedded)` runs!
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _stall = tokio::spawn(async move {
            if let Ok((_sock, _)) = listener.accept().await {
                sleep(Duration::from_millis(350)).await;
            }
        });

        let bridge = Arc::new(IntifaceBridge::new(format!("ws://{addr}"), None));
        let bridge_bg = bridge.clone();
        let connect_task = tokio::spawn(async move { bridge_bg.connect().await });

        // Give connect() time to acquire connect_lock and start connecting to the stalled server.
        sleep(Duration::from_millis(60)).await;

        bridge
            .set_target(BridgeTarget {
                mode: ServerMode::Embedded,
                url: format!("ws://{addr}"),
                preferred_device_name: None,
                embedded: EmbeddedServerConfig {
                    bluetooth_le: false,
                    websocket_devices: false,
                    simulated_device: true,
                    ..Default::default()
                },
            })
            .await;

        // `connect()` must recover onto Embedded instead of installing or failing with External!
        connect_task.await.unwrap().unwrap();
        let st = bridge.status().await;
        assert!(st.connected);
        assert_eq!(st.mode, ServerMode::Embedded);
        assert!(st.last_error.is_none());
        bridge.disconnect().await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_disconnect_during_slow_connect_never_leaves_bridge_connected() {
        let (url, _cmd_rx) = spawn_mock_intiface_v4().await;
        // Wrap a listener that delays the WebSocket handshake briefly so disconnect() lands mid-flight.
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy.local_addr().unwrap();
        let target_addr = url.trim_start_matches("ws://").to_string();
        let _proxy_task = tokio::spawn(async move {
            if let Ok((mut inbound, _)) = proxy.accept().await {
                sleep(Duration::from_millis(160)).await;
                if let Ok(mut outbound) = tokio::net::TcpStream::connect(&target_addr).await {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                }
            }
        });

        let bridge = Arc::new(IntifaceBridge::new(format!("ws://{proxy_addr}"), None));
        let bg = bridge.clone();
        let connect_task = tokio::spawn(async move { bg.connect().await });

        sleep(Duration::from_millis(50)).await;
        bridge.disconnect().await.unwrap();

        let connect_res = connect_task.await.unwrap();
        assert!(
            connect_res.is_err(),
            "in-flight connect must abort after explicit disconnect"
        );
        assert!(
            !bridge.connected().await,
            "bridge must remain disconnected after concurrent disconnect()"
        );
    }

    #[tokio::test]
    async fn zero_pause_ramp_skips_intermediate_stop_and_nan_intensity_is_safe() {
        // NaN intensity must clamp safely to 0.0 instead of propagating NaN.
        let cmd = make_output_cmd(OutputType::Vibrate, f64::NAN);
        match cmd {
            ClientDeviceOutputCommand::Vibrate(ClientDeviceCommandValue::Percent(v)) => {
                assert_eq!(v, 0.0);
            }
            other => panic!("unexpected output command: {other:?}"),
        }

        let (url, mut cmd_rx) = spawn_mock_intiface_v4().await;
        let bridge = IntifaceBridge::new(url, Some("Lush".into()));
        bridge.connect().await.unwrap();

        let (_tx, cancel_rx) = watch::channel(false);
        bridge
            .play_pattern(
                &[
                    HapticStep {
                        intensity: 0.3,
                        duration_ms: 25,
                        pause_ms: 0,
                    },
                    HapticStep {
                        intensity: 0.8,
                        duration_ms: 25,
                        pause_ms: 0,
                    },
                ],
                cancel_rx,
            )
            .await
            .unwrap();

        let mut seen = Vec::new();
        while let Ok(Some(msg)) =
            tokio::time::timeout(Duration::from_millis(150), cmd_rx.recv()).await
        {
            seen.push(msg);
        }
        assert_eq!(
            seen.len(),
            3,
            "expected 2 OutputCmd + 1 final StopCmd, got {seen:?}"
        );
        assert!(seen[0].starts_with("OutputCmd:"));
        assert!(seen[1].starts_with("OutputCmd:"));
        assert_eq!(seen[2], "StopCmd");
        bridge.disconnect().await.unwrap();
    }
}
