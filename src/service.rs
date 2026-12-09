use crate::config::{AppConfig, HapticStep, SafetyConfig, TierProfile};
use crate::intiface::{BridgeTarget, HapticBridge};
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
    stop_generation: u64,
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
                stop_generation: 0,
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
            .set_target(BridgeTarget::from_config(&new_config))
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
            inner.stop_generation = inner.stop_generation.wrapping_add(1);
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
            self.record_rejected(
                &tier_key,
                event.label.as_deref(),
                &source,
                event.confidence,
                &reason,
            )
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

        if !profile.enabled {
            let reason = format!("Tier {tier_key} is disabled");
            self.record_rejected(&tier_key, Some(&label), &source, event.confidence, &reason)
                .await;
            return TriggerResult {
                accepted: false,
                reason: Some(reason),
                profile: Some(profile),
                preempted: false,
            };
        }

        if profile.steps.is_empty() {
            let reason = format!("Tier {tier_key} has no vibration steps configured");
            self.record_rejected(&tier_key, Some(&label), &source, event.confidence, &reason)
                .await;
            return TriggerResult {
                accepted: false,
                reason: Some(reason),
                profile: Some(profile),
                preempted: false,
            };
        }

        let now_ms = (self.clock)();
        let (playback_id, cancel_rx, preempted, start_stop_gen) = {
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
                } else {
                    // Reject without disturbing the active playback or dropping its cancel channel!
                    let reason = if !safety.preempt_higher_priority {
                        format!(
                            "Tier {} is already active (preemption disabled)",
                            active.tier
                        )
                    } else {
                        format!("Higher-priority tier {} is already active", active.tier)
                    };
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
            }

            let id = inner.next_playback_id;
            inner.next_playback_id += 1;
            let start_stop_gen = inner.stop_generation;
            let (cancel_tx, cancel_rx) = watch::channel(false);
            inner.active = Some(ActivePlayback {
                id,
                tier: tier_key.clone(),
                priority: profile.priority,
                cancel_tx,
            });
            inner.state.active_tier = Some(tier_key.clone());
            (id, cancel_rx, preempted, start_stop_gen)
        };

        // Scale and safety-clamp every haptic step.
        let scaled_steps = scale_and_clamp_steps(&profile.steps, &safety);

        // Serialize device writes (if preempted, previous play_pattern exits immediately and drops lock).
        let _play_guard = self.playback_lock.lock().await;

        let mut started_playback = false;
        let result = if *cancel_rx.borrow() {
            Ok(false)
        } else {
            started_playback = true;
            if !self.bridge.connected().await {
                if let Err(err) = self.bridge.connect().await {
                    Err(err)
                } else if *cancel_rx.borrow() {
                    Ok(false)
                } else {
                    self.bridge.play_pattern(&scaled_steps, cancel_rx).await
                }
            } else {
                self.bridge.play_pattern(&scaled_steps, cancel_rx).await
            }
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
        let emergency_stopped = inner.stop_generation != start_stop_gen;

        match result {
            Ok(false) if emergency_stopped || !started_playback => {
                // Emergency-stopped or preempted before starting: do NOT consume cooldown.
                let reason = if emergency_stopped {
                    "Cancelled by emergency stop".to_string()
                } else {
                    "Preempted before playback started".to_string()
                };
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
            Ok(_completed_or_preempted_midway) => {
                let completed_ms = (self.clock)();
                inner
                    .last_triggered_ms
                    .insert(tier_key.clone(), completed_ms);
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

    /// Live-preview a draft vibration pattern (for TUI vibration editor & setup wizard).
    /// Always applies strict safety clamping, respects emergency stop, preempts any current
    /// playback, and does not consume normal tier cooldowns.
    pub async fn preview_pattern(
        &self,
        tier: &str,
        label: &str,
        steps: &[HapticStep],
        safety: &SafetyConfig,
    ) -> TriggerResult {
        let tier_key = tier.trim().to_lowercase();
        let display_label = if label.trim().is_empty() {
            format!("{tier_key} (preview)")
        } else {
            label.to_string()
        };

        if steps.is_empty() {
            let reason = format!("Tier {tier_key} has no vibration steps configured");
            self.record_rejected(&tier_key, Some(&display_label), "preview", None, &reason)
                .await;
            return TriggerResult {
                accepted: false,
                reason: Some(reason),
                profile: None,
                preempted: false,
            };
        }

        let (playback_id, cancel_rx, preempted, start_stop_gen) = {
            let mut inner = self.inner.lock().await;
            let preempted = if let Some(active) = inner.active.take() {
                let _ = active.cancel_tx.send(true);
                true
            } else {
                false
            };
            let id = inner.next_playback_id;
            inner.next_playback_id += 1;
            let start_stop_gen = inner.stop_generation;
            let (cancel_tx, cancel_rx) = watch::channel(false);
            inner.active = Some(ActivePlayback {
                id,
                tier: tier_key.clone(),
                priority: u8::MAX,
                cancel_tx,
            });
            inner.state.active_tier = Some(tier_key.clone());
            (id, cancel_rx, preempted, start_stop_gen)
        };

        let scaled_steps = scale_and_clamp_steps(steps, safety);
        let _play_guard = self.playback_lock.lock().await;

        let mut started_playback = false;
        let result = if *cancel_rx.borrow() {
            Ok(false)
        } else {
            started_playback = true;
            if !self.bridge.connected().await {
                if let Err(err) = self.bridge.connect().await {
                    Err(err)
                } else if *cancel_rx.borrow() {
                    Ok(false)
                } else {
                    self.bridge.play_pattern(&scaled_steps, cancel_rx).await
                }
            } else {
                self.bridge.play_pattern(&scaled_steps, cancel_rx).await
            }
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
        let emergency_stopped = inner.stop_generation != start_stop_gen;

        match result {
            Ok(false) if emergency_stopped || !started_playback => {
                let reason = if emergency_stopped {
                    "Cancelled by emergency stop".to_string()
                } else {
                    "Preempted before playback started".to_string()
                };
                inner.state.rejected_events += 1;
                Self::push_history(
                    &mut inner,
                    &self.event_tx,
                    HistoryEntry {
                        timestamp: Utc::now(),
                        tier: tier_key,
                        label: display_label,
                        source: "preview".into(),
                        accepted: false,
                        preempted,
                        confidence: None,
                        reason: Some(reason.clone()),
                    },
                );
                TriggerResult {
                    accepted: false,
                    reason: Some(reason),
                    profile: None,
                    preempted,
                }
            }
            Ok(_) => {
                inner.state.last_tier = Some(tier_key.clone());
                inner.state.last_label = Some(display_label.clone());
                inner.state.last_source = Some("preview".into());
                inner.state.last_triggered_at = Some(Utc::now());
                inner.state.accepted_events += 1;
                Self::push_history(
                    &mut inner,
                    &self.event_tx,
                    HistoryEntry {
                        timestamp: Utc::now(),
                        tier: tier_key,
                        label: display_label,
                        source: "preview".into(),
                        accepted: true,
                        preempted,
                        confidence: None,
                        reason: None,
                    },
                );
                TriggerResult {
                    accepted: true,
                    reason: None,
                    profile: None,
                    preempted,
                }
            }
            Err(err) => {
                let reason = err.to_string();
                inner.state.rejected_events += 1;
                Self::push_history(
                    &mut inner,
                    &self.event_tx,
                    HistoryEntry {
                        timestamp: Utc::now(),
                        tier: tier_key,
                        label: display_label,
                        source: "preview".into(),
                        accepted: false,
                        preempted,
                        confidence: None,
                        reason: Some(reason.clone()),
                    },
                );
                TriggerResult {
                    accepted: false,
                    reason: Some(reason),
                    profile: None,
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

fn scale_and_clamp_steps(steps: &[HapticStep], safety: &SafetyConfig) -> Vec<HapticStep> {
    const NON_FINITE_FAILSAFE_CAP: f64 = 0.5;
    let max_intensity = if safety.max_intensity.is_finite() {
        safety.max_intensity.clamp(0.05, 1.0)
    } else {
        NON_FINITE_FAILSAFE_CAP
    };
    let intensity_scale = if safety.intensity_scale.is_finite() {
        safety.intensity_scale.clamp(0.05, 2.0)
    } else {
        1.0
    };
    steps
        .iter()
        .take(crate::vibes::MAX_PATTERN_STEPS)
        .map(|step| {
            let base = if step.intensity.is_finite() {
                step.intensity.clamp(0.0, 1.0)
            } else {
                0.0
            };
            HapticStep {
                intensity: (base * intensity_scale).clamp(0.0, max_intensity),
                duration_ms: step.duration_ms.clamp(10, 10_000),
                pause_ms: step.pause_ms.min(10_000),
            }
        })
        .collect()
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

        async fn start_scanning(&self) -> anyhow::Result<()> {
            Ok(())
        }

        async fn stop_scanning(&self) -> anyhow::Result<()> {
            Ok(())
        }

        async fn set_target(&self, _target: BridgeTarget) {}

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
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            AppConfig::default(),
        ));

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

    #[tokio::test]
    async fn lower_priority_tier_does_not_interrupt_higher_priority_playback() {
        let bridge = Arc::new(MockBridge::new(true, false, 280));
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            AppConfig::default(),
        ));

        let svc1 = service.clone();
        let started = tokio::time::Instant::now();
        let jackpot_task = tokio::spawn(async move {
            svc1.trigger(LootEvent {
                tier: "jackpot".into(),
                label: Some("Divine Orb".into()),
                source: Some("audio".into()),
                confidence: None,
            })
            .await
        });

        tokio::time::sleep(Duration::from_millis(40)).await;

        let trash_res = service
            .trigger(LootEvent {
                tier: "trash".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await;

        assert!(
            !trash_res.accepted,
            "trash must be rejected while jackpot is active"
        );
        assert!(trash_res.reason.unwrap().contains("Higher-priority"));

        let jackpot_res = jackpot_task.await.unwrap();
        let elapsed = started.elapsed();
        assert!(jackpot_res.accepted);
        assert!(
            elapsed >= Duration::from_millis(240),
            "jackpot must NOT be cut short by trash (elapsed: {elapsed:?})"
        );
        assert_eq!(bridge.recorded.lock().await.len(), 1);
    }

    #[tokio::test]
    async fn preemption_disabled_protects_active_pattern_and_emergency_stop_preserves_cooldown() {
        let now = Arc::new(AtomicI64::new(50_000));
        let clock_ref = now.clone();
        let bridge = Arc::new(MockBridge::new(true, false, 300));
        let mut cfg = AppConfig::default();
        cfg.safety.preempt_higher_priority = false;
        let service = Arc::new(LootHapticsService::with_clock(
            bridge.clone(),
            cfg,
            Arc::new(move || clock_ref.load(Ordering::Relaxed)),
        ));

        let svc1 = service.clone();
        let trash_task = tokio::spawn(async move {
            svc1.trigger(LootEvent {
                tier: "trash".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await
        });

        tokio::time::sleep(Duration::from_millis(40)).await;

        let blocked = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await;
        assert!(!blocked.accepted);
        assert!(blocked.reason.unwrap().contains("preemption disabled"));

        // Emergency stop must cancel trash immediately without consuming trash cooldown.
        service.emergency_stop().await.unwrap();
        let trash_res = trash_task.await.unwrap();
        assert!(!trash_res.accepted);
        assert!(trash_res.reason.unwrap().contains("emergency stop"));

        // Immediate retry of trash at exact same timestamp must succeed (cooldown not consumed).
        let retry = service
            .trigger(LootEvent {
                tier: "trash".into(),
                label: None,
                source: Some("cli".into()),
                confidence: None,
            })
            .await;
        assert!(retry.accepted);
    }

    #[tokio::test]
    async fn disabled_tier_and_empty_steps_are_rejected_without_vibrating() {
        let bridge = Arc::new(MockBridge::new(true, false, 0));
        let mut cfg = AppConfig::default();
        cfg.tiers.get_mut("trash").unwrap().enabled = false;
        cfg.tiers.get_mut("normal").unwrap().steps.clear();
        let service = LootHapticsService::new(bridge.clone(), cfg);

        let disabled = service
            .trigger(LootEvent {
                tier: "trash".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await;
        assert!(!disabled.accepted);
        assert!(disabled.reason.unwrap().contains("disabled"));

        let empty = service
            .trigger(LootEvent {
                tier: "normal".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await;
        assert!(!empty.accepted);
        assert!(empty.reason.unwrap().contains("no vibration steps"));
        assert!(bridge.recorded.lock().await.is_empty());
    }

    #[tokio::test]
    async fn preview_pattern_clamps_safety_and_does_not_consume_normal_cooldown() {
        let now = Arc::new(AtomicI64::new(20_000));
        let clock_ref = now.clone();
        let bridge = Arc::new(MockBridge::new(true, false, 0));
        let service = LootHapticsService::with_clock(
            bridge.clone(),
            AppConfig::default(),
            Arc::new(move || clock_ref.load(Ordering::Relaxed)),
        );

        let draft_steps = vec![HapticStep {
            intensity: 0.95,
            duration_ms: 120,
            pause_ms: 0,
        }];
        let draft_safety = SafetyConfig {
            max_intensity: 0.45,
            intensity_scale: 1.5,
            preempt_higher_priority: true,
        };

        let preview = service
            .preview_pattern("jackpot", "Jackpot Draft", &draft_steps, &draft_safety)
            .await;
        assert!(preview.accepted);

        // Immediately trigger real jackpot at exact same timestamp — must succeed!
        let real = service
            .trigger(LootEvent {
                tier: "jackpot".into(),
                label: None,
                source: Some("audio".into()),
                confidence: None,
            })
            .await;
        assert!(real.accepted);

        let recorded = bridge.recorded.lock().await;
        assert_eq!(recorded.len(), 2);
        assert!((recorded[0][0].intensity - 0.45).abs() < 1e-6);
    }

    #[tokio::test]
    async fn preview_pattern_fails_safe_on_nan_safety_and_honors_emergency_stop() {
        let bridge = Arc::new(MockBridge::new(true, false, 120));
        let service = Arc::new(LootHapticsService::new(
            bridge.clone(),
            AppConfig::default(),
        ));

        let nan_safety = SafetyConfig {
            max_intensity: f64::NAN,
            intensity_scale: f64::INFINITY,
            preempt_higher_priority: true,
        };
        let scaled = scale_and_clamp_steps(
            &vec![
                HapticStep {
                    intensity: 1.0,
                    duration_ms: 100,
                    pause_ms: 0,
                };
                30
            ],
            &nan_safety,
        );
        assert_eq!(scaled.len(), crate::vibes::MAX_PATTERN_STEPS);
        assert!(
            (scaled[0].intensity - 0.5).abs() < 1e-6,
            "NaN max_intensity must fail safe to 0.50, not 1.0"
        );

        let svc = service.clone();
        let preview_handle = tokio::spawn(async move {
            svc.preview_pattern(
                "jackpot",
                "Emergency Stop Preview",
                &[HapticStep {
                    intensity: 0.9,
                    duration_ms: 500,
                    pause_ms: 0,
                }],
                &SafetyConfig::default(),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        service.emergency_stop().await.unwrap();
        let res = preview_handle.await.unwrap();
        assert!(!res.accepted);
        assert!(res.reason.unwrap().contains("emergency stop"));
        assert_eq!(service.state().await.rejected_events, 1);
    }
}
