use crate::config::{AppConfig, HapticStep, TierProfile};
use crate::intiface::HapticBridge;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock, broadcast, watch};

const MAX_HISTORY_EVENTS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LootEvent {
    pub tier: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerResult {
    pub accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<TierProfile>,
    pub preempted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LootHapticsState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_triggered_at: Option<DateTime<Utc>>,
    pub accepted_events: u64,
    pub rejected_events: u64,
    pub preempted_events: u64,
    pub active_tier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub timestamp: DateTime<Utc>,
    pub tier: String,
    pub label: String,
    pub source: String,
    pub accepted: bool,
    pub preempted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

struct ActivePlayback {
    id: u64,
    tier: String,
    priority: u8,
    cancel_tx: watch::Sender<bool>,
}

struct InnerState {
    last_triggered_ms: HashMap<String, i64>,
    state: LootHapticsState,
    active: Option<ActivePlayback>,
    next_playback_id: u64,
    history: VecDeque<HistoryEntry>,
}

pub struct LootHapticsService {
    bridge: Arc<dyn HapticBridge>,
    config: RwLock<AppConfig>,
    inner: Mutex<InnerState>,
    playback_lock: Mutex<()>,
    event_tx: broadcast::Sender<HistoryEntry>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl LootHapticsService {
    pub fn new(bridge: Arc<dyn HapticBridge>, config: AppConfig) -> Self {
        Self::with_clock(bridge, config, Arc::new(|| Utc::now().timestamp_millis()))
    }

    pub fn with_clock(
        bridge: Arc<dyn HapticBridge>,
        config: AppConfig,
        clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> Self {
        let (event_tx, _) = broadcast::channel(256);
        Self {
            bridge,
            config: RwLock::new(config),
            inner: Mutex::new(InnerState {
                last_triggered_ms: HashMap::new(),
                state: LootHapticsState::default(),
                active: None,
                next_playback_id: 1,
                history: VecDeque::with_capacity(MAX_HISTORY_EVENTS),
            }),
            playback_lock: Mutex::new(()),
            event_tx,
            clock,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<HistoryEntry> {
        self.event_tx.subscribe()
    }

    pub async fn config(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn update_config(&self, new_config: AppConfig) {
        self.bridge
            .set_target(
                new_config.intiface_url.clone(),
                new_config.device_name.clone(),
            )
            .await;
        *self.config.write().await = new_config;
    }

    pub async fn state(&self) -> LootHapticsState {
        self.inner.lock().await.state.clone()
    }

    pub async fn history(&self) -> Vec<HistoryEntry> {
        self.inner.lock().await.history.iter().cloned().collect()
    }

    /// Emergency stop: immediately cancels any active pattern and stops all devices on Intiface.
    pub async fn emergency_stop(&self) -> anyhow::Result<()> {
        {
            let mut inner = self.inner.lock().await;
            if let Some(active) = inner.active.take() {
                let _ = active.cancel_tx.send(true);
            }
            inner.state.active_tier = None;
        }
        self.bridge.stop_all().await
    }

    pub async fn trigger(&self, event: LootEvent) -> TriggerResult {
        let tier_key = event.tier.trim().to_lowercase();
        let source = event
            .source
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "manual".to_string());

        let (profile, safety) = {
            let cfg = self.config.read().await;
            (cfg.tiers.get(&tier_key).cloned(), cfg.safety.clone())
        };

        let Some(profile) = profile else {
            let reason = format!("Unknown tier: {}", event.tier);
            self.record_rejected(&tier_key, event.label.as_deref(), &source, event.confidence, &reason)
                .await;
            return TriggerResult {
                accepted: false,
                reason: Some(reason),
                profile: None,
                preempted: false,
            };
        };

        let label = event
            .label
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| profile.label.clone());

        let now_ms = (self.clock)();
        let (playback_id, cancel_rx, preempted) = {
            let mut inner = self.inner.lock().await;

            // Check cooldown before modifying active state.
            if let Some(&last_ms) = inner.last_triggered_ms.get(&tier_key)
                && now_ms.saturating_sub(last_ms) < profile.cooldown_ms as i64
            {
                let remaining = (profile.cooldown_ms as i64) - now_ms.saturating_sub(last_ms);
                let reason = format!("Tier {tier_key} is cooling down ({remaining}ms remaining)");
                Self::push_history(
                    &mut inner,
                    &self.event_tx,
                    HistoryEntry {
                        timestamp: Utc::now(),
                        tier: tier_key.clone(),
                        label: label.clone(),
                        source: source.clone(),
                        accepted: false,
                        preempted: false,
                        confidence: event.confidence,
                        reason: Some(reason.clone()),
                    },
                );
                inner.state.rejected_events += 1;
                return TriggerResult {
                    accepted: false,
                    reason: Some(reason),
                    profile: Some(profile),
                    preempted: false,
                };
            }

            let mut preempted = false;
            if let Some(active) = inner.active.as_ref() {
                if active.tier == tier_key {
                    let reason = format!("Tier {tier_key} is already active");
                    Self::push_history(
                        &mut inner,
                        &self.event_tx,
                        HistoryEntry {
                            timestamp: Utc::now(),
                            tier: tier_key.clone(),
                            label: label.clone(),
                            source: source.clone(),
                            accepted: false,
                            preempted: false,
                            confidence: event.confidence,
                            reason: Some(reason.clone()),
                        },
                    );
                    inner.state.rejected_events += 1;
                    return TriggerResult {
                        accepted: false,
                        reason: Some(reason),
                        profile: Some(profile),
                        preempted: false,
                    };
                }

                if safety.preempt_higher_priority && profile.priority > active.priority {
                    let _ = active.cancel_tx.send(true);
                    preempted = true;
                    inner.state.preempted_events += 1;
                }
            }

            let id = inner.next_playback_id;
            inner.next_playback_id += 1;
            let (cancel_tx, cancel_rx) = watch::channel(false);
            inner.active = Some(ActivePlayback {
                id,
                tier: tier_key.clone(),
                priority: profile.priority,
                cancel_tx,
            });
            inner.state.active_tier = Some(tier_key.clone());
            (id, cancel_rx, preempted)
        };

        // Scale and safety-clamp every haptic step.
        let scaled_steps: Vec<HapticStep> = profile
            .steps
            .iter()
            .map(|step| HapticStep {
                intensity: (step.intensity * safety.intensity_scale)
                    .clamp(0.0, safety.max_intensity),
                duration_ms: step.duration_ms,
                pause_ms: step.pause_ms,
            })
            .collect();

        // Serialize device writes (if preempted, previous play_pattern exits immediately and drops lock).
        let _play_guard = self.playback_lock.lock().await;

        let result = if !self.bridge.connected().await {
            if let Err(err) = self.bridge.connect().await {
                Err(err)
            } else {
                self.bridge.play_pattern(&scaled_steps, cancel_rx).await
            }
        } else {
            self.bridge.play_pattern(&scaled_steps, cancel_rx).await
        };

        let mut inner = self.inner.lock().await;
        if inner
            .active
            .as_ref()
            .map(|a| a.id == playback_id)
            .unwrap_or(false)
        {
            inner.active = None;
            inner.state.active_tier = None;
        }

        match result {
            Ok(_completed_without_cancel) => {
                let completed_ms = (self.clock)();
                inner.last_triggered_ms.insert(tier_key.clone(), completed_ms);
                inner.state.last_tier = Some(tier_key.clone());
                inner.state.last_label = Some(label.clone());
                inner.state.last_source = Some(source.clone());
                inner.state.last_triggered_at = Some(Utc::now());
                inner.state.accepted_events += 1;

                Self::push_history(
                    &mut inner,
                    &self.event_tx,
                    HistoryEntry {
                        timestamp: Utc::now(),
                        tier: tier_key,
                        label,
                        source,
                        accepted: true,
                        preempted,
                        confidence: event.confidence,
                        reason: None,
                    },
                );

                TriggerResult {
                    accepted: true,
                    reason: None,
                    profile: Some(profile),
                    preempted,
                }
            }
            Err(err) => {
                // Do NOT consume cooldown when the bridge fails!
                let reason = err.to_string();
                inner.state.rejected_events += 1;
                Self::push_history(
                    &mut inner,
                    &self.event_tx,
                    HistoryEntry {
                        timestamp: Utc::now(),
                        tier: tier_key,
                        label,
                        source,
                        accepted: false,
                        preempted,
                        confidence: event.confidence,
                        reason: Some(reason.clone()),
                    },
                );
                TriggerResult {
                    accepted: false,
                    reason: Some(reason),
                    profile: Some(profile),
                    preempted,
                }
            }
        }
    }

    async fn record_rejected(
        &self,
        tier: &str,
        label: Option<&str>,
        source: &str,
        confidence: Option<f32>,
        reason: &str,
    ) {
        let mut inner = self.inner.lock().await;
        inner.state.rejected_events += 1;
        Self::push_history(
            &mut inner,
            &self.event_tx,
            HistoryEntry {
                timestamp: Utc::now(),
                tier: tier.to_string(),
                label: label.unwrap_or(tier).to_string(),
                source: source.to_string(),
                accepted: false,
                preempted: false,
                confidence,
                reason: Some(reason.to_string()),
            },
        );
    }

    fn push_history(
        inner: &mut InnerState,
        tx: &broadcast::Sender<HistoryEntry>,
        entry: HistoryEntry,
    ) {
        if inner.history.len() >= MAX_HISTORY_EVENTS {
            inner.history.pop_front();
        }
        inner.history.push_back(entry.clone());
        let _ = tx.send(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intiface::BridgeStatus;
    use anyhow::bail;
    use async_trait::async_trait;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    use tokio::time::Duration;

    struct MockBridge {
        connected: AtomicBool,
        fail_play: AtomicBool,
        connect_count: AtomicUsize,
        stop_count: AtomicUsize,
        delay_ms: u64,
        recorded: Mutex<Vec<Vec<HapticStep>>>,
    }

    impl MockBridge {
        fn new(connected: bool, fail_play: bool, delay_ms: u64) -> Self {
            Self {
                connected: AtomicBool::new(connected),
                fail_play: AtomicBool::new(fail_play),
                connect_count: AtomicUsize::new(0),
                stop_count: AtomicUsize::new(0),
                delay_ms,
                recorded: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl HapticBridge for MockBridge {
        async fn status(&self) -> BridgeStatus {
            BridgeStatus {
                connected: self.connected.load(Ordering::Relaxed),
                url: "ws://mock".into(),
                ..Default::default()
            }
        }

        async fn connected(&self) -> bool {
            self.connected.load(Ordering::Relaxed)
        }

        async fn connect(&self) -> anyhow::Result<()> {
            self.connected.store(true, Ordering::Relaxed);
            self.connect_count.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        async fn disconnect(&self) -> anyhow::Result<()> {
            self.connected.store(false, Ordering::Relaxed);
            Ok(())
        }

        async fn stop_all(&self) -> anyhow::Result<()> {
            self.stop_count.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        async fn set_target(&self, _url: String, _preferred: Option<String>) {}

        async fn play_pattern(
            &self,
            steps: &[HapticStep],
            mut cancel: watch::Receiver<bool>,
        ) -> anyhow::Result<bool> {
            if self.fail_play.load(Ordering::Relaxed) {
                bail!("bridge offline");
            }
            self.recorded.lock().await.push(steps.to_vec());
            if self.delay_ms > 0 {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(self.delay_ms)) => Ok(true),
                    _ = cancel.changed() => Ok(false),
                }
            } else {
                Ok(true)
            }
        }
    }

    #[tokio::test]
    async fn connects_on_first_trigger_and_clamps_safety_max_intensity() {
        let bridge = Arc::new(MockBridge::new(false, false, 0));
        let mut cfg = AppConfig::default();
        cfg.safety.max_intensity = 0.6;
        let service = LootHapticsService::new(bridge.clone(), cfg);

        let res = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: Some("Divine Orb".into()),
                source: Some("audio".into()),
                confidence: Some(12.5),
            })
            .await;

        assert!(res.accepted);
        assert_eq!(bridge.connect_count.load(Ordering::Relaxed), 1);
        let recorded = bridge.recorded.lock().await;
        assert_eq!(recorded.len(), 1);
        assert!(recorded[0].iter().all(|s| s.intensity <= 0.6001));
    }

    #[tokio::test]
    async fn enforces_cooldown_and_does_not_consume_on_bridge_failure() {
        let now = Arc::new(AtomicI64::new(10_000));
        let clock_ref = now.clone();
        let bridge = Arc::new(MockBridge::new(true, true, 0));
        let service = LootHapticsService::with_clock(
            bridge.clone(),
            AppConfig::default(),
            Arc::new(move || clock_ref.load(Ordering::Relaxed)),
        );

        // Fails first -> must not consume cooldown.
        let failed = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: None,
                source: None,
                confidence: None,
            })
            .await;
        assert!(!failed.accepted);
        assert_eq!(service.state().await.rejected_events, 1);

        // Recover bridge -> immediate retry at exact same timestamp must succeed!
        bridge.fail_play.store(false, Ordering::Relaxed);
        let ok = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: None,
                source: None,
                confidence: None,
            })
            .await;
        assert!(ok.accepted);

        // 200 ms later (< 800 ms jackpot cooldown) -> must reject.
        now.store(10_200, Ordering::Relaxed);
        let cooled = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: None,
                source: None,
                confidence: None,
            })
            .await;
        assert!(!cooled.accepted);
        assert!(cooled.reason.unwrap().contains("cooling down"));
    }

    #[tokio::test]
    async fn higher_priority_tier_preempts_lower_priority_playback() {
        let bridge = Arc::new(MockBridge::new(true, false, 600));
        let service = Arc::new(LootHapticsService::new(bridge.clone(), AppConfig::default()));

        let svc1 = service.clone();
        let slow_trash = tokio::spawn(async move {
            svc1.trigger(LootEvent {
                tier: "trash".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await
        });

        tokio::time::sleep(Duration::from_millis(50)).await;

        let jackpot = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: Some("Mirror of Kalandra".into()),
                source: Some("audio".into()),
                confidence: None,
            })
            .await;

        let trash_res = slow_trash.await.unwrap();
        assert!(trash_res.accepted);
        assert!(jackpot.accepted);
        assert!(jackpot.preempted);
        assert_eq!(service.state().await.preempted_events, 1);
    }
}
