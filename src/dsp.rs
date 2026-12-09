use crate::config::{AppConfig, AudioSignature, SoundMode, TierProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectionBand {
    Audible,
    Ultrasonic,
    Legacy,
}

impl DetectionBand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audible => "audible",
            Self::Ultrasonic => "ultrasonic",
            Self::Legacy => "legacy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToneMatch {
    pub tier: String,
    pub label: String,
    pub band: DetectionBand,
    pub avg_snr: f32,
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToneTrace {
    pub timestamp_ms: u64,
    pub rms: f32,
    pub band: DetectionBand,
    pub best_frequencies_hz: Vec<f32>,
    pub best_snr: f32,
    pub matched_tier: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SignalTelemetry {
    pub rms: f32,
    pub peak_snr: f32,
    pub peak_freq_hz: Option<f32>,
    pub active_band: Option<DetectionBand>,
}

#[derive(Debug, Clone)]
pub struct DetectorOptions {
    pub sample_rate: u32,
    pub frame_size: usize,
    pub hop_size: usize,
    pub min_rms: f32,
    pub min_snr_ratio: f32,
    pub min_consecutive_hops: usize,
    pub max_gap_ms: u64,
    pub max_pattern_ms: u64,
    pub max_twist_ratio: f64,
}

impl DetectorOptions {
    pub fn for_sample_rate(sample_rate: u32, min_rms: f32, min_snr_ratio: f32) -> Self {
        // Scale frame size cleanly to ~21 ms and hop to ~5.3 ms (75% overlap) up to 192 kHz DACs.
        let frame_size = match sample_rate {
            0..=24_000 => 512,
            24_001..=52_000 => 1024,
            52_001..=104_000 => 2048,
            _ => 4096,
        };
        let hop_size = (frame_size / 4).max(128);
        Self {
            sample_rate: sample_rate.max(8_000),
            frame_size,
            hop_size,
            min_rms,
            min_snr_ratio,
            min_consecutive_hops: 3,
            max_gap_ms: 420,
            max_pattern_ms: 1_800,
            max_twist_ratio: 18.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SymbolKey(Vec<u32>);

impl SymbolKey {
    fn from_freqs(freqs: &[f32]) -> Self {
        let mut rounded: Vec<u32> = freqs.iter().map(|f| f.round() as u32).collect();
        rounded.sort_unstable();
        Self(rounded)
    }
}

#[derive(Debug, Clone)]
struct FreqBin {
    freq_hz: f32,
    coeff: f64,
    guard_lo_coeff: f64,
    guard_hi_coeff: f64,
}

#[derive(Debug, Clone)]
struct BandPattern {
    tier: String,
    label: String,
    symbols: Vec<SymbolKey>,
}

#[derive(Debug, Clone)]
struct ObservedSymbol {
    key: SymbolKey,
    snr: f32,
    timestamp_ms: u64,
}

struct BandMatcher {
    band: DetectionBand,
    bins: Vec<FreqBin>,
    bin_index: BTreeMap<u32, usize>,
    unique_symbols: Vec<(SymbolKey, Vec<usize>)>,
    patterns: Vec<BandPattern>,
    longest_pattern: usize,
    // State machine
    sequence: Vec<ObservedSymbol>,
    candidate_symbol: Option<SymbolKey>,
    candidate_hops: usize,
    candidate_snr_sum: f32,
    missed_hops_since_active: usize,
    last_emitted_symbol: Option<SymbolKey>,
    last_emitted_ms: u64,
    non_match_hops_since_emitted: usize,
}

impl BandMatcher {
    fn new(
        band: DetectionBand,
        entries: Vec<(String, String, AudioSignature)>,
        sample_rate: u32,
        frame_size: usize,
    ) -> Option<Self> {
        let nyquist = (sample_rate as f32) * 0.48;
        let bin_width = (sample_rate as f32) / (frame_size as f32);
        // Outside Hann main lobe (2 * bin_width) so pure sine leaks < -30 dB into guards.
        let guard_offset_hz = match band {
            DetectionBand::Ultrasonic => (bin_width * 3.6).max(170.0),
            DetectionBand::Audible => (bin_width * 2.9).max(135.0),
            DetectionBand::Legacy => (bin_width * 2.8).max(130.0),
        };

        let mut patterns = Vec::new();
        let mut unique_freq_keys: BTreeMap<u32, f32> = BTreeMap::new();
        let mut symbol_set: BTreeMap<Vec<u32>, SymbolKey> = BTreeMap::new();

        for (tier, label, sig) in entries {
            if sig.tones.is_empty() {
                continue;
            }
            let mut symbols = Vec::new();
            let mut valid = true;
            for sym in &sig.tones {
                if sym.frequencies_hz.is_empty() {
                    valid = false;
                    break;
                }
                for &f in &sym.frequencies_hz {
                    if !f.is_finite()
                        || f <= guard_offset_hz + 20.0
                        || f + guard_offset_hz >= nyquist
                    {
                        valid = false;
                        break;
                    }
                    unique_freq_keys.insert(f.round() as u32, f);
                }
                if !valid {
                    break;
                }
                let key = SymbolKey::from_freqs(&sym.frequencies_hz);
                symbol_set.insert(key.0.clone(), key.clone());
                symbols.push(key);
            }
            if valid && !symbols.is_empty() {
                patterns.push(BandPattern {
                    tier,
                    label,
                    symbols,
                });
            }
        }

        if patterns.is_empty() {
            return None;
        }

        patterns.sort_by_key(|a| std::cmp::Reverse(a.symbols.len()));
        let longest_pattern = patterns.iter().map(|p| p.symbols.len()).max().unwrap_or(0);

        let mut bins = Vec::with_capacity(unique_freq_keys.len());
        let mut bin_index = BTreeMap::new();
        for (idx, (key, freq_hz)) in unique_freq_keys.into_iter().enumerate() {
            let coeff = goertzel_coeff(freq_hz as f64, sample_rate as f64);
            let guard_lo_coeff =
                goertzel_coeff((freq_hz - guard_offset_hz) as f64, sample_rate as f64);
            let guard_hi_coeff =
                goertzel_coeff((freq_hz + guard_offset_hz) as f64, sample_rate as f64);
            bins.push(FreqBin {
                freq_hz,
                coeff,
                guard_lo_coeff,
                guard_hi_coeff,
            });
            bin_index.insert(key, idx);
        }

        let unique_symbols = symbol_set
            .into_values()
            .map(|sym| {
                let idxs = sym.0.iter().map(|k| bin_index[k]).collect();
                (sym, idxs)
            })
            .collect();

        Some(Self {
            band,
            bins,
            bin_index,
            unique_symbols,
            patterns,
            longest_pattern,
            sequence: Vec::new(),
            candidate_symbol: None,
            candidate_hops: 0,
            candidate_snr_sum: 0.0,
            missed_hops_since_active: 0,
            last_emitted_symbol: None,
            last_emitted_ms: 0,
            non_match_hops_since_emitted: 0,
        })
    }

    fn inspect_windowed(
        &mut self,
        windowed: &[f64],
        rms: f32,
        timestamp_ms: u64,
        opts: &DetectorOptions,
    ) -> (Option<ToneMatch>, ToneTrace) {
        // Expire stale sequence entries before evaluating this frame.
        if let Some(last) = self.sequence.last()
            && timestamp_ms.saturating_sub(last.timestamp_ms) > opts.max_gap_ms
        {
            self.sequence.clear();
            self.last_emitted_symbol = None;
        }

        // Minimum absolute Goertzel power threshold proportional to min_rms and Hann window gain (0.5 * N).
        let hann_gain = 0.5 * (windowed.len() as f64);
        let min_tone_amp = (opts.min_rms as f64) * 0.45;
        let min_tone_power = (min_tone_amp * hann_gain * 0.5).powi(2).max(1e-8);

        let mut powers = vec![0.0_f64; self.bins.len()];
        let mut snrs = vec![0.0_f64; self.bins.len()];

        for (idx, bin) in self.bins.iter().enumerate() {
            let p = goertzel_power(windowed, bin.coeff);
            let p_lo = goertzel_power(windowed, bin.guard_lo_coeff);
            let p_hi = goertzel_power(windowed, bin.guard_hi_coeff);
            // Average flanking power plus tiny floor to avoid divide-by-zero on synthetic pure tones.
            let noise = 0.5 * (p_lo + p_hi) + min_tone_power * 0.015;
            powers[idx] = p;
            snrs[idx] = p / noise;
        }

        // Score every symbol configured in this band.
        let mut best_sym: Option<(&SymbolKey, f64, f64)> = None; // (key, score_snr, min_power)
        let mut second_score = 0.0_f64;

        for (sym, idxs) in &self.unique_symbols {
            if idxs.len() == 1 {
                let i = idxs[0];
                let p = powers[i];
                let s = snrs[i];
                if p < min_tone_power || s < opts.min_snr_ratio as f64 {
                    continue;
                }
                // Check against strongest OTHER narrowband tonal bin in the band for single-tone selectivity.
                let other_tonal_max_p = powers
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| j != i && snrs[j] >= (opts.min_snr_ratio as f64) * 0.75)
                    .map(|(_, &val)| val)
                    .fold(0.0_f64, f64::max);
                if other_tonal_max_p > 0.0 && p < other_tonal_max_p * 1.75 {
                    continue;
                }
                if let Some((_, cur_s, _)) = best_sym {
                    if s > cur_s {
                        second_score = cur_s;
                        best_sym = Some((sym, s, p));
                    } else if s > second_score {
                        second_score = s;
                    }
                } else {
                    best_sym = Some((sym, s, p));
                }
            } else {
                // Multi-tone (DTMF-style dual-tone): ALL tones in the symbol must stand out cleanly.
                let mut min_p = f64::MAX;
                let mut max_p = 0.0_f64;
                let mut min_s = f64::MAX;
                let mut ok = true;
                for &i in idxs {
                    let p = powers[i];
                    let s = snrs[i];
                    if p < min_tone_power || s < opts.min_snr_ratio as f64 {
                        ok = false;
                        break;
                    }
                    min_p = min_p.min(p);
                    max_p = max_p.max(p);
                    min_s = min_s.min(s);
                }
                if !ok {
                    continue;
                }
                // Reject huge power imbalance ("twist") between the two tones.
                if min_p <= 0.0 || (max_p / min_p) > opts.max_twist_ratio {
                    continue;
                }
                // Reject dense multi-note chords where >= 2 unrelated band bins are also strongly tonal.
                // Using local SNR (not raw power alone) prevents low-mid heavy pink combat noise or
                // a single game chime from rejecting valid high-SNR cues.
                let other_tonal_bins = powers
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| !idxs.contains(j))
                    .filter(|&(j, &p)| {
                        snrs[j] >= (opts.min_snr_ratio as f64) * 0.85 && p > min_p * 0.85
                    })
                    .count();
                if other_tonal_bins >= 2 {
                    continue;
                }

                if let Some((_, cur_s, _)) = best_sym {
                    if min_s > cur_s {
                        second_score = cur_s;
                        best_sym = Some((sym, min_s, min_p));
                    } else if min_s > second_score {
                        second_score = min_s;
                    }
                } else {
                    best_sym = Some((sym, min_s, min_p));
                }
            }
        }

        let detected = best_sym.and_then(|(sym, score, _)| {
            if second_score > 0.0 && score < second_score * 1.25 {
                None
            } else {
                Some((sym.clone(), score as f32))
            }
        });

        let Some((sym_key, snr)) = detected else {
            self.non_match_hops_since_emitted = self.non_match_hops_since_emitted.saturating_add(1);
            // Allow 1 transient missed hop while sustaining a symbol without dropping candidate state.
            self.missed_hops_since_active = self.missed_hops_since_active.saturating_add(1);
            if self.missed_hops_since_active > 1 {
                self.candidate_symbol = None;
                self.candidate_hops = 0;
                self.candidate_snr_sum = 0.0;
            }
            let (top_idx, &top_snr) = snrs
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap_or((0, &0.0));
            let top_freq = self.bins.get(top_idx).map(|b| b.freq_hz);
            return (
                None,
                ToneTrace {
                    timestamp_ms,
                    rms,
                    band: self.band,
                    best_frequencies_hz: top_freq.into_iter().collect(),
                    best_snr: top_snr as f32,
                    matched_tier: None,
                    reason: "no-qualified-symbol".into(),
                },
            );
        };

        self.missed_hops_since_active = 0;
        let freqs: Vec<f32> = sym_key
            .0
            .iter()
            .filter_map(|k| self.bin_index.get(k).map(|&i| self.bins[i].freq_hz))
            .collect();

        if self.candidate_symbol.as_ref() == Some(&sym_key) {
            self.candidate_hops += 1;
            self.candidate_snr_sum += snr;
        } else {
            self.candidate_symbol = Some(sym_key.clone());
            self.candidate_hops = 1;
            self.candidate_snr_sum = snr;
        }

        if self.candidate_hops < opts.min_consecutive_hops {
            return (
                None,
                ToneTrace {
                    timestamp_ms,
                    rms,
                    band: self.band,
                    best_frequencies_hz: freqs,
                    best_snr: snr,
                    matched_tier: None,
                    reason: "confirming-symbol".into(),
                },
            );
        }

        // Determine whether this is a new symbol (or repeated after an explicit silence gap >= 2 hops).
        let is_duplicate_still_ringing = self.last_emitted_symbol.as_ref() == Some(&sym_key)
            && self.non_match_hops_since_emitted < 2
            && timestamp_ms.saturating_sub(self.last_emitted_ms) < 240;

        self.non_match_hops_since_emitted = 0;

        if is_duplicate_still_ringing {
            self.last_emitted_ms = timestamp_ms;
            if let Some(last) = self.sequence.last_mut() {
                last.timestamp_ms = timestamp_ms;
            }
            return (
                None,
                ToneTrace {
                    timestamp_ms,
                    rms,
                    band: self.band,
                    best_frequencies_hz: freqs,
                    best_snr: snr,
                    matched_tier: None,
                    reason: "symbol-held".into(),
                },
            );
        }

        let avg_sym_snr = self.candidate_snr_sum / (self.candidate_hops as f32);
        self.last_emitted_symbol = Some(sym_key.clone());
        self.last_emitted_ms = timestamp_ms;

        self.sequence.push(ObservedSymbol {
            key: sym_key,
            snr: avg_sym_snr,
            timestamp_ms,
        });
        while self.sequence.len() > self.longest_pattern {
            self.sequence.remove(0);
        }

        // Match longest pattern suffix within max_pattern_ms window.
        let mut matched: Option<ToneMatch> = None;
        for pattern in &self.patterns {
            let plen = pattern.symbols.len();
            if self.sequence.len() < plen {
                continue;
            }
            let slice = &self.sequence[self.sequence.len() - plen..];
            let span_ms = slice
                .last()
                .unwrap()
                .timestamp_ms
                .saturating_sub(slice.first().unwrap().timestamp_ms);
            if span_ms > opts.max_pattern_ms {
                continue;
            }
            let matches = slice
                .iter()
                .zip(pattern.symbols.iter())
                .all(|(obs, expected)| &obs.key == expected);
            if matches {
                let avg_snr = slice.iter().map(|o| o.snr).sum::<f32>() / (plen as f32);
                matched = Some(ToneMatch {
                    tier: pattern.tier.clone(),
                    label: pattern.label.clone(),
                    band: self.band,
                    avg_snr,
                    timestamp_ms,
                });
                self.sequence.clear();
                break;
            }
        }

        let trace = ToneTrace {
            timestamp_ms,
            rms,
            band: self.band,
            best_frequencies_hz: freqs,
            best_snr: snr,
            matched_tier: matched.as_ref().map(|m| m.tier.clone()),
            reason: if matched.is_some() {
                "matched".into()
            } else {
                "sequence-building".into()
            },
        };
        (matched, trace)
    }
}

pub struct TonePatternDetector {
    options: DetectorOptions,
    hann_window: Vec<f64>,
    ring: Vec<f32>,
    ring_pos: usize,
    windowed: Vec<f64>,
    bands: Vec<BandMatcher>,
    total_samples: u64,
    last_telemetry: SignalTelemetry,
}

impl TonePatternDetector {
    pub fn from_config(config: &AppConfig, sample_rate: u32) -> Self {
        let opts = DetectorOptions::for_sample_rate(
            sample_rate,
            config.audio.min_rms,
            config.audio.min_snr_ratio,
        );
        Self::new(
            &config.tiers,
            config.audio.mode,
            config.audio.dual_band,
            opts,
        )
    }

    pub fn new(
        profiles: &BTreeMap<String, TierProfile>,
        mode: SoundMode,
        dual_band: bool,
        options: DetectorOptions,
    ) -> Self {
        let hann_window = build_hann_window(options.frame_size);
        let mut bands = Vec::new();

        match mode {
            SoundMode::Audible => {
                let audible_entries: Vec<_> = profiles
                    .iter()
                    .filter_map(|(tier, p)| {
                        p.audio
                            .clone()
                            .map(|sig| (tier.clone(), p.label.clone(), sig))
                    })
                    .collect();
                if let Some(m) = BandMatcher::new(
                    DetectionBand::Audible,
                    audible_entries,
                    options.sample_rate,
                    options.frame_size,
                ) {
                    bands.push(m);
                }
                if dual_band {
                    let ultra_entries: Vec<_> = profiles
                        .iter()
                        .filter_map(|(tier, p)| {
                            p.ultrasonic
                                .clone()
                                .map(|sig| (tier.clone(), p.label.clone(), sig))
                        })
                        .collect();
                    if let Some(m) = BandMatcher::new(
                        DetectionBand::Ultrasonic,
                        ultra_entries,
                        options.sample_rate,
                        options.frame_size,
                    ) {
                        bands.push(m);
                    }
                }
            }
            SoundMode::Ultrasonic => {
                let ultra_entries: Vec<_> = profiles
                    .iter()
                    .filter_map(|(tier, p)| {
                        p.ultrasonic
                            .clone()
                            .map(|sig| (tier.clone(), p.label.clone(), sig))
                    })
                    .collect();
                if let Some(m) = BandMatcher::new(
                    DetectionBand::Ultrasonic,
                    ultra_entries,
                    options.sample_rate,
                    options.frame_size,
                ) {
                    bands.push(m);
                }
            }
            SoundMode::Legacy => {
                let legacy_entries: Vec<_> = profiles
                    .iter()
                    .filter_map(|(tier, p)| {
                        let sig = p
                            .audio
                            .as_ref()
                            .filter(|s| s.tones.iter().all(|t| t.frequencies_hz.len() == 1))
                            .cloned()
                            .or_else(|| crate::config::legacy_signature(tier));
                        sig.map(|s| (tier.clone(), p.label.clone(), s))
                    })
                    .collect();
                if let Some(m) = BandMatcher::new(
                    DetectionBand::Legacy,
                    legacy_entries,
                    options.sample_rate,
                    options.frame_size,
                ) {
                    bands.push(m);
                }
            }
        }

        let frame_size = options.frame_size;
        Self {
            options,
            hann_window,
            ring: Vec::with_capacity(frame_size * 2),
            ring_pos: 0,
            windowed: vec![0.0; frame_size],
            bands,
            total_samples: 0,
            last_telemetry: SignalTelemetry::default(),
        }
    }

    pub fn telemetry(&self) -> SignalTelemetry {
        self.last_telemetry
    }

    pub fn active_bands(&self) -> Vec<DetectionBand> {
        self.bands.iter().map(|b| b.band).collect()
    }

    /// Push arbitrary-length mono f32 audio samples and collect ALL matches in order.
    #[cfg(test)]
    pub fn push(&mut self, samples: &[f32]) -> Vec<ToneMatch> {
        self.push_with_trace(samples, |_| {})
    }

    /// Push mono f32 audio samples, invoking `on_trace` per analyzed frame/band and returning all matches.
    pub fn push_with_trace<F>(&mut self, samples: &[f32], mut on_trace: F) -> Vec<ToneMatch>
    where
        F: FnMut(ToneTrace),
    {
        let mut matches = Vec::new();
        self.ring.extend_from_slice(samples);

        while self.ring.len() - self.ring_pos >= self.options.frame_size {
            let frame_end_sample = self.total_samples + (self.options.frame_size as u64);
            let timestamp_ms =
                (frame_end_sample * 1_000) / (self.options.sample_rate.max(1) as u64);

            let frame = &self.ring[self.ring_pos..self.ring_pos + self.options.frame_size];
            let mut energy = 0.0_f64;
            for i in 0..self.options.frame_size {
                let s = frame[i] as f64;
                energy += s * s;
                self.windowed[i] = s * self.hann_window[i];
            }
            let rms = (energy / (self.options.frame_size as f64)).sqrt() as f32;

            let mut frame_telemetry = SignalTelemetry {
                rms,
                peak_snr: 0.0,
                peak_freq_hz: None,
                active_band: None,
            };

            if rms < self.options.min_rms || self.bands.is_empty() {
                for band in &mut self.bands {
                    // Advance silence counters so repeated symbols & timeouts work cleanly.
                    band.non_match_hops_since_emitted =
                        band.non_match_hops_since_emitted.saturating_add(1);
                    band.missed_hops_since_active = band.missed_hops_since_active.saturating_add(1);
                    if band.missed_hops_since_active > 1 {
                        band.candidate_symbol = None;
                        band.candidate_hops = 0;
                        band.candidate_snr_sum = 0.0;
                    }
                    on_trace(ToneTrace {
                        timestamp_ms,
                        rms,
                        band: band.band,
                        best_frequencies_hz: Vec::new(),
                        best_snr: 0.0,
                        matched_tier: None,
                        reason: "below-rms-threshold".into(),
                    });
                }
            } else {
                for band in &mut self.bands {
                    let (maybe_match, trace) =
                        band.inspect_windowed(&self.windowed, rms, timestamp_ms, &self.options);
                    if trace.best_snr > frame_telemetry.peak_snr {
                        frame_telemetry.peak_snr = trace.best_snr;
                        frame_telemetry.peak_freq_hz = trace.best_frequencies_hz.first().copied();
                        frame_telemetry.active_band = Some(band.band);
                    }
                    on_trace(trace);
                    if let Some(m) = maybe_match {
                        matches.push(m);
                    }
                }
            }

            self.last_telemetry = frame_telemetry;

            // Advance cursor by hop_size (75% overlap) in O(1) time.
            self.ring_pos += self.options.hop_size;
            self.total_samples += self.options.hop_size as u64;
        }

        if self.ring_pos > 0 {
            self.ring.drain(..self.ring_pos);
            self.ring_pos = 0;
        }

        matches
    }
}

fn build_hann_window(len: usize) -> Vec<f64> {
    if len <= 1 {
        return vec![1.0; len];
    }
    let denom = (len - 1) as f64;
    (0..len)
        .map(|i| 0.5 * (1.0 - ((2.0 * PI * (i as f64)) / denom).cos()))
        .collect()
}

#[inline]
fn goertzel_coeff(freq_hz: f64, sample_rate: f64) -> f64 {
    2.0 * ((2.0 * PI * freq_hz) / sample_rate).cos()
}

#[inline]
fn goertzel_power(windowed: &[f64], coeff: f64) -> f64 {
    let mut s1 = 0.0_f64;
    let mut s2 = 0.0_f64;
    for &sample in windowed {
        let next = sample + coeff * s1 - s2;
        s2 = s1;
        s1 = next;
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AppConfig, default_audible_signature, default_ultrasonic_signature};

    fn render_signature(
        sig: &AudioSignature,
        sample_rate: u32,
        tone_ms: u32,
        pause_ms: u32,
        amplitude: f32,
    ) -> Vec<f32> {
        let tone_samples = ((sample_rate as u64 * tone_ms as u64) / 1000) as usize;
        let pause_samples = ((sample_rate as u64 * pause_ms as u64) / 1000) as usize;
        let fade_samples = ((sample_rate as u64 * 6) / 1000).max(1) as usize;
        let mut out = Vec::new();
        for sym in &sig.tones {
            let n_freqs = sym.frequencies_hz.len().max(1) as f32;
            for i in 0..tone_samples {
                let attack = (i as f32 / fade_samples as f32).min(1.0);
                let release = ((tone_samples - i) as f32 / fade_samples as f32).min(1.0);
                let env = attack.min(release);
                let mut v = 0.0_f32;
                for &hz in &sym.frequencies_hz {
                    let phase = 2.0 * std::f32::consts::PI * hz * (i as f32) / (sample_rate as f32);
                    v += phase.sin();
                }
                out.push((v / n_freqs) * amplitude * env);
            }
            out.extend(std::iter::repeat_n(0.0_f32, pause_samples));
        }
        // Trailing silence so the last frame completes cleanly.
        out.extend(std::iter::repeat_n(0.0_f32, 2048));
        out
    }

    fn deterministic_noise(len: usize, amplitude: f32, seed: u64) -> Vec<f32> {
        // Simple xorshift64* broadband noise (deterministic, zero external crates).
        let mut state = seed.max(1);
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let val = state.wrapping_mul(0x2545F4914F6CDD1D);
            let unit = ((val >> 40) as f32 / ((1u32 << 24) as f32)) * 2.0 - 1.0;
            out.push(unit * amplitude);
        }
        out
    }

    #[test]
    fn detects_all_six_audible_tiers_cleanly() {
        let cfg = AppConfig::default();
        for &tier in AppConfig::loot_tier_names() {
            let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
            let sig = default_audible_signature(tier).unwrap();
            let audio = render_signature(&sig, 48_000, 65, 30, 0.25);
            let matches = detector.push(&audio);
            assert_eq!(matches.len(), 1, "expected exactly 1 match for {tier}");
            assert_eq!(matches[0].tier, tier);
            assert_eq!(matches[0].band, DetectionBand::Audible);
        }
    }

    #[test]
    fn detects_all_six_ultrasonic_tiers_at_48k_and_44k1() {
        let cfg = AppConfig::default();
        for sample_rate in [48_000_u32, 44_100_u32] {
            for &tier in AppConfig::loot_tier_names() {
                let mut detector = TonePatternDetector::from_config(&cfg, sample_rate);
                let sig = default_ultrasonic_signature(tier).unwrap();
                let audio = render_signature(&sig, sample_rate, 65, 30, 0.18);
                let matches = detector.push(&audio);
                assert_eq!(
                    matches.len(),
                    1,
                    "expected ultrasonic match for {tier} at {sample_rate}Hz"
                );
                assert_eq!(matches[0].tier, tier);
                assert_eq!(matches[0].band, DetectionBand::Ultrasonic);
            }
        }
    }

    #[test]
    fn detects_quiet_cue_buried_under_loud_combat_noise() {
        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let sig = default_audible_signature("jackpot").unwrap();
        let cue = render_signature(&sig, 48_000, 65, 30, 0.12);
        // Broadband combat noise 3x louder than the cue!
        let mut mixed = deterministic_noise(cue.len(), 0.36, 42);
        for (dst, src) in mixed.iter_mut().zip(cue.iter()) {
            *dst = (*dst + *src).clamp(-1.0, 1.0);
        }
        let matches = detector.push(&mixed);
        assert_eq!(
            matches.len(),
            1,
            "should recover jackpot cue under loud noise"
        );
        assert_eq!(matches[0].tier, "jackpot");
    }

    #[test]
    fn zero_false_positives_on_long_broadband_combat_noise() {
        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        // 15 seconds of loud broadband noise + low-mid combat bass/explosions.
        let mut noise = deterministic_noise(48_000 * 15, 0.5, 1337);
        for (i, sample) in noise.iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            *sample = (*sample
                + 0.3 * (2.0 * std::f32::consts::PI * 180.0 * t).sin()
                + 0.2 * (2.0 * std::f32::consts::PI * 640.0 * t).sin())
            .clamp(-1.0, 1.0);
        }
        let matches = detector.push(&noise);
        assert!(
            matches.is_empty(),
            "expected zero false positives on 15s combat noise, got: {matches:?}"
        );
    }

    #[test]
    fn expires_stale_partial_sequence_over_time() {
        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let sig = default_audible_signature("trash").unwrap();
        let first_only = AudioSignature {
            tones: vec![sig.tones[0].clone()],
        };
        let second_only = AudioSignature {
            tones: vec![sig.tones[1].clone()],
        };

        let mut audio = render_signature(&first_only, 48_000, 65, 0, 0.25);
        // Insert 1.5 seconds of silence (exceeds max_gap_ms = 420 ms)
        audio.extend(std::iter::repeat_n(0.0_f32, 48_000 + 24_000));
        audio.extend(render_signature(&second_only, 48_000, 65, 0, 0.25));

        let matches = detector.push(&audio);
        assert!(
            matches.is_empty(),
            "stale partial tone from 1.5s earlier must not trigger false match"
        );
    }

    #[test]
    fn processes_back_to_back_drops_in_single_chunk_and_tiny_chunks() {
        let cfg = AppConfig::default();
        let rare = render_signature(
            &default_audible_signature("rare").unwrap(),
            48_000,
            65,
            30,
            0.25,
        );
        let jackpot = render_signature(
            &default_audible_signature("jackpot").unwrap(),
            48_000,
            65,
            30,
            0.25,
        );
        let mut combined = Vec::new();
        combined.extend_from_slice(&rare);
        combined.extend(std::iter::repeat_n(0.0_f32, 12_000));
        combined.extend_from_slice(&jackpot);

        // Single huge push: must return BOTH matches (old TS version dropped second match!).
        let mut det_big = TonePatternDetector::from_config(&cfg, 48_000);
        let big_matches = det_big.push(&combined);
        assert_eq!(big_matches.len(), 2);
        assert_eq!(big_matches[0].tier, "rare");
        assert_eq!(big_matches[1].tier, "jackpot");

        // Irregular 37-sample chunks: must produce identical matches.
        let mut det_small = TonePatternDetector::from_config(&cfg, 48_000);
        let mut small_matches = Vec::new();
        for chunk in combined.chunks(37) {
            small_matches.extend(det_small.push(chunk));
        }
        assert_eq!(small_matches.len(), 2);
        assert_eq!(small_matches[0].tier, "rare");
        assert_eq!(small_matches[1].tier, "jackpot");
    }

    #[test]
    fn supports_legacy_single_tone_mode() {
        let mut cfg = AppConfig::default();
        cfg.audio.mode = SoundMode::Legacy;
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let legacy_rare = crate::config::legacy_signature("rare").unwrap();
        let audio = render_signature(&legacy_rare, 48_000, 75, 45, 0.25);
        let matches = detector.push(&audio);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].tier, "rare");
        assert_eq!(matches[0].band, DetectionBand::Legacy);
    }

    fn pink_like_combat_noise(len: usize, amplitude: f32, seed: u64) -> Vec<f32> {
        // Paul Kellet-style 1/f pink noise filter simulating realistic low-mid heavy game audio.
        let white = deterministic_noise(len, 1.0, seed);
        let (mut b0, mut b1, mut b2) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut out = Vec::with_capacity(len);
        for w in white {
            b0 = 0.99765 * b0 + w * 0.0990460;
            b1 = 0.96300 * b1 + w * 0.2965164;
            b2 = 0.57000 * b2 + w * 1.0526913;
            let pink = (b0 + b1 + b2 + w * 0.1848) * 0.22;
            out.push((pink * amplitude).clamp(-1.0, 1.0));
        }
        out
    }

    #[test]
    fn detects_jackpot_under_pink_combat_noise_and_unrelated_game_chime() {
        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let sig = default_audible_signature("jackpot").unwrap();
        let cue = render_signature(&sig, 48_000, 68, 28, 0.24);
        // Heavy 1/f pink combat noise (>2x louder than cue) + loud non-band chimes + weaker 2000 Hz resonance.
        let mut mixed = pink_like_combat_noise(cue.len(), 0.55, 777);
        for (i, (dst, src)) in mixed.iter_mut().zip(cue.iter()).enumerate() {
            let t = i as f32 / 48_000.0;
            let game_chimes = 0.22 * (2.0 * std::f32::consts::PI * 1450.0 * t).sin()
                + 0.18 * (2.0 * std::f32::consts::PI * 2520.0 * t).sin()
                + 0.06 * (2.0 * std::f32::consts::PI * 2000.0 * t).sin();
            *dst = (*dst + *src + game_chimes).clamp(-1.0, 1.0);
        }
        let matches = detector.push(&mixed);
        assert_eq!(
            matches.len(),
            1,
            "jackpot must be recovered under heavy pink combat noise + interfering game chimes"
        );
        assert_eq!(matches[0].tier, "jackpot");
    }

    #[test]
    fn zero_false_positives_on_pink_noise_and_dense_musical_chords() {
        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let mut audio = pink_like_combat_noise(48_000 * 12, 0.55, 9001);
        for (i, sample) in audio.iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            // Dense 4-tone synthetic chord hitting multiple band frequencies simultaneously must be rejected.
            let chord = 0.15
                * ((2.0 * std::f32::consts::PI * 1700.0 * t).sin()
                    + (2.0 * std::f32::consts::PI * 2000.0 * t).sin()
                    + (2.0 * std::f32::consts::PI * 2750.0 * t).sin()
                    + (2.0 * std::f32::consts::PI * 3100.0 * t).sin());
            *sample = (*sample * 0.5 + chord).clamp(-1.0, 1.0);
        }
        let matches = detector.push(&audio);
        assert!(
            matches.is_empty(),
            "expected zero false positives on pink noise + dense chords, got {matches:?}"
        );
    }

    #[test]
    fn detects_audible_and_ultrasonic_at_192khz_high_res_dac() {
        let cfg = AppConfig::default();
        let mut detector = TonePatternDetector::from_config(&cfg, 192_000);

        let audible = render_signature(
            &default_audible_signature("jackpot").unwrap(),
            192_000,
            68,
            28,
            0.25,
        );
        let m1 = detector.push(&audible);
        assert_eq!(m1.len(), 1);
        assert_eq!(m1[0].tier, "jackpot");
        assert_eq!(m1[0].band, DetectionBand::Audible);

        let ultra = render_signature(
            &default_ultrasonic_signature("unique").unwrap(),
            192_000,
            68,
            28,
            0.22,
        );
        let m2 = detector.push(&ultra);
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].tier, "unique");
        assert_eq!(m2[0].band, DetectionBand::Ultrasonic);
    }

    #[test]
    fn detects_consecutive_identical_symbols_separated_by_pause() {
        let mut cfg = AppConfig::default();
        let repeated = AudioSignature {
            tones: vec![
                crate::config::ToneSymbol::dual(1700.0, 2750.0),
                crate::config::ToneSymbol::dual(1700.0, 2750.0),
                crate::config::ToneSymbol::dual(2300.0, 3550.0),
            ],
        };
        cfg.tiers.get_mut("jackpot").unwrap().audio = Some(repeated.clone());
        let mut detector = TonePatternDetector::from_config(&cfg, 48_000);
        let audio = render_signature(&repeated, 48_000, 65, 28, 0.25);
        let matches = detector.push(&audio);
        assert_eq!(
            matches.len(),
            1,
            "pattern with repeated consecutive symbol [a, a, i] must trigger"
        );
        assert_eq!(matches[0].tier, "jackpot");
    }
}
