use crate::config::{AppConfig, HapticStep, SafetyConfig, default_tiers};
use anyhow::{Result, bail};

pub const MAX_PATTERN_STEPS: usize = 16;

#[derive(Debug, Clone, Copy)]
pub struct VibrationPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub steps: &'static [(f64, u64, u64)],
}

impl VibrationPreset {
    pub fn to_steps(self) -> Vec<HapticStep> {
        self.steps
            .iter()
            .map(|&(intensity, duration_ms, pause_ms)| HapticStep {
                intensity,
                duration_ms,
                pause_ms,
            })
            .collect()
    }
}

pub const VIBRATION_PRESETS: &[VibrationPreset] = &[
    VibrationPreset {
        id: "tap",
        name: "Gentle Tap",
        description: "Single soft pulse",
        steps: &[(0.22, 100, 0)],
    },
    VibrationPreset {
        id: "double-tap",
        name: "Double Tap",
        description: "Two crisp taps",
        steps: &[(0.32, 85, 45), (0.42, 95, 0)],
    },
    VibrationPreset {
        id: "ramp",
        name: "Rising Ramp",
        description: "Three-step escalating climb",
        steps: &[(0.30, 90, 35), (0.55, 100, 35), (0.80, 120, 0)],
    },
    VibrationPreset {
        id: "heartbeat",
        name: "Heartbeat",
        description: "Rhythmic double-beat pulse",
        steps: &[
            (0.65, 80, 60),
            (0.45, 90, 200),
            (0.70, 80, 60),
            (0.50, 100, 0),
        ],
    },
    VibrationPreset {
        id: "rumble",
        name: "Sustained Rumble",
        description: "Steady medium buzz",
        steps: &[(0.60, 400, 0)],
    },
    VibrationPreset {
        id: "wave",
        name: "Burst Wave",
        description: "Four-step crest and tail",
        steps: &[
            (0.45, 90, 30),
            (0.75, 100, 30),
            (0.95, 110, 40),
            (0.60, 120, 0),
        ],
    },
    VibrationPreset {
        id: "jackpot",
        name: "Jackpot Surge",
        description: "Five-step celebratory burst",
        steps: &[
            (0.82, 90, 25),
            (1.0, 95, 25),
            (1.0, 120, 35),
            (0.90, 140, 45),
            (1.0, 180, 0),
        ],
    },
];

pub fn find_preset(query: &str) -> Option<&'static VibrationPreset> {
    let q = query.trim().to_lowercase();
    VIBRATION_PRESETS
        .iter()
        .find(|p| p.id == q || p.name.eq_ignore_ascii_case(&q))
}

/// Return the index of the built-in preset matching `steps`, if any.
pub fn matching_preset_index(steps: &[HapticStep]) -> Option<usize> {
    VIBRATION_PRESETS.iter().position(|preset| {
        preset.steps.len() == steps.len()
            && preset
                .steps
                .iter()
                .zip(steps.iter())
                .all(|(&(pi, pd, pp), s)| {
                    (pi - s.intensity).abs() < 1e-3 && pd == s.duration_ms && pp == s.pause_ms
                })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VibrationFeel {
    Gentle,
    Balanced,
    Intense,
    Custom,
}

impl VibrationFeel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Gentle => "Gentle",
            Self::Balanced => "Balanced",
            Self::Intense => "Intense",
            Self::Custom => "Custom",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Gentle => "Gentle (cap 55%, scale 70%)",
            Self::Balanced => "Balanced (cap 85%, scale 100%)",
            Self::Intense => "Intense (cap 100%, scale 125%)",
            Self::Custom => "Custom (manual cap & scale)",
        }
    }

    pub fn detect(safety: &SafetyConfig) -> Self {
        let eq = |a: f64, b: f64| (a - b).abs() < 0.015;
        if eq(safety.max_intensity, 0.55) && eq(safety.intensity_scale, 0.70) {
            Self::Gentle
        } else if eq(safety.max_intensity, 0.85) && eq(safety.intensity_scale, 1.00) {
            Self::Balanced
        } else if eq(safety.max_intensity, 1.00) && eq(safety.intensity_scale, 1.25) {
            Self::Intense
        } else {
            Self::Custom
        }
    }

    pub fn apply(self, safety: &mut SafetyConfig) {
        match self {
            Self::Gentle => {
                safety.max_intensity = 0.55;
                safety.intensity_scale = 0.70;
            }
            Self::Balanced => {
                safety.max_intensity = 0.85;
                safety.intensity_scale = 1.00;
            }
            Self::Intense => {
                safety.max_intensity = 1.00;
                safety.intensity_scale = 1.25;
            }
            Self::Custom => {}
        }
    }

    pub fn cycle_next(self) -> Self {
        match self {
            Self::Gentle => Self::Balanced,
            Self::Balanced => Self::Intense,
            Self::Intense | Self::Custom => Self::Gentle,
        }
    }

    pub fn cycle_prev(self) -> Self {
        match self {
            Self::Gentle => Self::Intense,
            Self::Balanced => Self::Gentle,
            Self::Intense | Self::Custom => Self::Balanced,
        }
    }
}

/// Returns tier keys in ergonomic UI order: loot tiers low->high, Client.txt events, then custom tiers.
pub fn ordered_tier_keys(config: &AppConfig) -> Vec<String> {
    const CANONICAL: &[&str] = &[
        "trash",
        "normal",
        "magic",
        "rare",
        "unique",
        "jackpot",
        "death",
        "level_up",
        "whisper",
        "area_entered",
    ];
    let mut keys = Vec::with_capacity(config.tiers.len());
    for &name in CANONICAL {
        if config.tiers.contains_key(name) {
            keys.push(name.to_string());
        }
    }
    for key in config.tiers.keys() {
        if !keys.iter().any(|k| k == key) {
            keys.push(key.clone());
        }
    }
    keys
}

/// Parse an intensity string formatted either as a float ("0.65") or percentage ("65%").
pub fn parse_intensity_value(raw: &str, max_allowed: f64) -> Result<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Intensity cannot be empty");
    }
    let val = if let Some(pct) = trimmed.strip_suffix('%') {
        let num: f64 = pct
            .trim()
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid percentage '{raw}'"))?;
        num / 100.0
    } else {
        trimmed
            .parse::<f64>()
            .map_err(|_| anyhow::anyhow!("Invalid number '{raw}'"))?
    };
    if !val.is_finite() || val < 0.0 || val > max_allowed {
        bail!(
            "Intensity '{raw}' out of range (expected 0.0..={max_allowed:.2} or 0%..={:.0}%)",
            max_allowed * 100.0
        );
    }
    let rounded = (val * 1000.0).round() / 1000.0;
    Ok(if rounded == 0.0 { 0.0 } else { rounded })
}

/// Parse a vibration pattern spec like `"0.4:100:30,0.8:150"` or `"40%:100:30, 80%:150"`.
/// Each comma-separated step is `intensity:duration_ms[:pause_ms]`.
pub fn parse_steps_spec(spec: &str) -> Result<Vec<HapticStep>> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        bail!("Steps specification cannot be empty (example: \"0.4:100:30,0.8:150\")");
    }

    let mut steps = Vec::new();
    for (idx, part) in trimmed.split(',').enumerate() {
        let item = part.trim();
        if item.is_empty() {
            bail!("Empty step entry at position {}", idx + 1);
        }
        let fields: Vec<&str> = item.split(':').map(str::trim).collect();
        if fields.len() < 2 || fields.len() > 3 {
            bail!(
                "Invalid step '{}' at position {} (expected intensity:duration_ms[:pause_ms])",
                item,
                idx + 1
            );
        }
        let intensity = parse_intensity_value(fields[0], 1.0)?;
        let dur_str = fields[1].strip_suffix("ms").unwrap_or(fields[1]).trim();
        let duration_ms: u64 = dur_str
            .parse()
            .map_err(|_| anyhow::anyhow!("Invalid duration '{}' at step {}", fields[1], idx + 1))?;
        if !(10..=10_000).contains(&duration_ms) {
            bail!(
                "Duration {}ms at step {} must be between 10 and 10000 ms",
                duration_ms,
                idx + 1
            );
        }
        let pause_ms = if fields.len() == 3 {
            let pause_str = fields[2].strip_suffix("ms").unwrap_or(fields[2]).trim();
            let p: u64 = pause_str.parse().map_err(|_| {
                anyhow::anyhow!("Invalid pause '{}' at step {}", fields[2], idx + 1)
            })?;
            if p > 10_000 {
                bail!(
                    "Pause {}ms at step {} must be between 0 and 10000 ms",
                    p,
                    idx + 1
                );
            }
            p
        } else {
            0
        };
        steps.push(HapticStep {
            intensity,
            duration_ms,
            pause_ms,
        });
    }

    if steps.is_empty() {
        bail!("Pattern must contain at least 1 step");
    }
    if steps.len() > MAX_PATTERN_STEPS {
        bail!(
            "Pattern has {} steps (maximum allowed is {})",
            steps.len(),
            MAX_PATTERN_STEPS
        );
    }

    Ok(steps)
}

pub fn format_steps_compact(steps: &[HapticStep]) -> String {
    steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let pct = (s.intensity * 100.0).round() as u32;
            if i + 1 < steps.len() && s.pause_ms > 0 {
                format!("{pct}%:{}ms+{}ms", s.duration_ms, s.pause_ms)
            } else {
                format!("{pct}%:{}ms", s.duration_ms)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Compute total playback duration including inter-step pauses (trailing pause on last step ignored).
pub fn pattern_total_ms(steps: &[HapticStep]) -> u64 {
    let mut total = 0_u64;
    for (idx, step) in steps.iter().enumerate() {
        total = total.saturating_add(step.duration_ms);
        if idx + 1 < steps.len() {
            total = total.saturating_add(step.pause_ms);
        }
    }
    total
}

pub fn effective_step_intensity(intensity: f64, safety: &SafetyConfig) -> f64 {
    let scale = if safety.intensity_scale.is_finite() {
        safety.intensity_scale.clamp(0.05, 2.0)
    } else {
        1.0
    };
    let cap = if safety.max_intensity.is_finite() {
        safety.max_intensity.clamp(0.05, 1.0)
    } else {
        0.5
    };
    let raw = if intensity.is_finite() {
        intensity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (raw * scale).clamp(0.0, cap)
}

pub fn pattern_effective_peak(steps: &[HapticStep], safety: &SafetyConfig) -> f64 {
    steps
        .iter()
        .map(|s| effective_step_intensity(s.intensity, safety))
        .fold(0.0_f64, f64::max)
}

/// Render a compact Unicode sparkline representing each step's effective vibration intensity.
pub fn format_pattern_sparkline(steps: &[HapticStep], safety: &SafetyConfig) -> String {
    const BARS: &[char] = &['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if steps.is_empty() {
        return "·".to_string();
    }
    let mut out = String::with_capacity(steps.len() * 3);
    for step in steps {
        let eff = effective_step_intensity(step.intensity, safety);
        if eff <= 0.001 {
            out.push('·');
        } else {
            let idx = ((eff * (BARS.len() as f64 - 1.0)).round() as usize).min(BARS.len() - 1);
            out.push(BARS[idx]);
        }
    }
    out
}

/// Reset a tier back to its built-in default configuration (returns false if tier has no built-in default).
pub fn reset_tier_to_default(config: &mut AppConfig, tier: &str) -> bool {
    let defaults = default_tiers();
    let key = tier.trim().to_lowercase();
    if let Some(def) = defaults.get(&key) {
        config.tiers.insert(key, def.clone());
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steps_spec_floats_and_percentages() {
        let steps = parse_steps_spec("0.4:100:30, 80%:150ms, 100%:200ms:0ms").unwrap();
        assert_eq!(steps.len(), 3);
        assert!((steps[0].intensity - 0.4).abs() < 1e-6);
        assert_eq!(steps[0].duration_ms, 100);
        assert_eq!(steps[0].pause_ms, 30);
        assert!((steps[1].intensity - 0.8).abs() < 1e-6);
        assert_eq!(steps[1].duration_ms, 150);
        assert_eq!(steps[1].pause_ms, 0);
        assert!((steps[2].intensity - 1.0).abs() < 1e-6);
        assert_eq!(steps[2].duration_ms, 200);
    }

    #[test]
    fn rejects_invalid_steps_specs() {
        assert!(parse_steps_spec("").is_err());
        assert!(parse_steps_spec("1.5:100").is_err());
        assert!(parse_steps_spec("120%:100").is_err());
        assert!(parse_steps_spec("-0.1:100").is_err());
        assert!(parse_steps_spec("0.5:5").is_err()); // < 10ms
        assert!(parse_steps_spec("0.5:20000").is_err()); // > 10s
        assert!(parse_steps_spec("0.5:100:20000").is_err()); // pause > 10s
        assert!(parse_steps_spec("0.5").is_err());
        let too_many = vec!["0.5:50"; MAX_PATTERN_STEPS + 1].join(",");
        assert!(parse_steps_spec(&too_many).is_err());
    }

    #[test]
    fn computes_duration_sparkline_and_safety_capped_peak() {
        let steps = vec![
            HapticStep {
                intensity: 0.0,
                duration_ms: 100,
                pause_ms: 50,
            },
            HapticStep {
                intensity: 0.5,
                duration_ms: 120,
                pause_ms: 40,
            },
            HapticStep {
                intensity: 1.0,
                duration_ms: 200,
                pause_ms: 999, // last step pause ignored in playback
            },
        ];
        assert_eq!(pattern_total_ms(&steps), 100 + 50 + 120 + 40 + 200);

        let safety = SafetyConfig {
            max_intensity: 0.6,
            intensity_scale: 1.2,
            preempt_higher_priority: true,
        };
        assert!((pattern_effective_peak(&steps, &safety) - 0.6).abs() < 1e-6);
        let spark = format_pattern_sparkline(&steps, &safety);
        assert_eq!(spark.chars().count(), 3);
        assert!(spark.starts_with('·'));
    }

    #[test]
    fn vibration_feel_roundtrips_and_cycles() {
        let mut safety = SafetyConfig::default();
        for feel in [
            VibrationFeel::Gentle,
            VibrationFeel::Balanced,
            VibrationFeel::Intense,
        ] {
            feel.apply(&mut safety);
            assert_eq!(VibrationFeel::detect(&safety), feel);
        }
        safety.max_intensity = 0.77;
        assert_eq!(VibrationFeel::detect(&safety), VibrationFeel::Custom);
    }

    #[test]
    fn presets_are_all_valid_and_findable() {
        assert!(!VIBRATION_PRESETS.is_empty());
        for (idx, preset) in VIBRATION_PRESETS.iter().enumerate() {
            assert!(find_preset(preset.id).is_some());
            assert!(find_preset(preset.name).is_some());
            let steps = preset.to_steps();
            assert_eq!(matching_preset_index(&steps), Some(idx));
            assert!(!steps.is_empty());
            assert!(steps.len() <= MAX_PATTERN_STEPS);
            for s in steps {
                assert!((0.0..=1.0).contains(&s.intensity));
                assert!((10..=10_000).contains(&s.duration_ms));
            }
        }
        let zero = parse_intensity_value("-0.0", 1.0).unwrap();
        assert!(zero == 0.0 && zero.is_sign_positive());
    }

    #[test]
    fn ordered_tier_keys_places_loot_then_events_then_custom() {
        let mut cfg = AppConfig::default();
        cfg.tiers
            .insert("boss_kill".into(), cfg.tiers["jackpot"].clone());
        let keys = ordered_tier_keys(&cfg);
        assert_eq!(keys[0], "trash");
        assert_eq!(keys[5], "jackpot");
        assert_eq!(keys[6], "death");
        assert_eq!(keys.last().map(String::as_str), Some("boss_kill"));
    }
}
