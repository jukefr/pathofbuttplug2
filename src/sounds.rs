use crate::config::{
    AppConfig, AudioSignature, SoundMode, default_audible_signature, default_ultrasonic_signature,
    legacy_signature,
};
use anyhow::{Context, Result, bail};
use hound::{SampleFormat, WavSpec, WavWriter};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundPreset {
    pub tier: String,
    pub filename: String,
    pub label: String,
    pub mode: SoundMode,
    pub tones: Vec<Vec<f32>>,
    pub tone_ms: u32,
    pub pause_ms: u32,
    pub amplitude: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundFileInfo {
    #[serde(flatten)]
    pub preset: SoundPreset,
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundPackManifest {
    pub sample_rate: u32,
    pub mode: SoundMode,
    pub format: String,
    pub files: Vec<SoundPreset>,
}

pub fn tier_filename(tier: &str) -> String {
    match tier {
        "trash" => "1trash.wav".into(),
        "normal" => "2currency.wav".into(),
        "magic" => "3magic.wav".into(),
        "rare" => "4maps.wav".into(),
        "unique" => "5uniques.wav".into(),
        "jackpot" => "6jackpot.wav".into(),
        other => format!("{other}.wav"),
    }
}

pub fn build_presets(config: &AppConfig, mode: SoundMode) -> Vec<SoundPreset> {
    let mut presets = Vec::new();
    for &tier in AppConfig::loot_tier_names() {
        let Some(profile) = config.tiers.get(tier) else {
            continue;
        };
        let sig = match mode {
            SoundMode::Audible => profile
                .audio
                .clone()
                .or_else(|| default_audible_signature(tier)),
            SoundMode::Ultrasonic => profile
                .ultrasonic
                .clone()
                .or_else(|| default_ultrasonic_signature(tier)),
            SoundMode::Legacy => legacy_signature(tier),
        };
        let Some(sig) = sig else {
            continue;
        };

        let (tone_ms, pause_ms, amplitude) = match (mode, tier) {
            (SoundMode::Ultrasonic, _) => (68, 28, 0.24),
            (SoundMode::Legacy, "jackpot") => (65, 35, 0.30),
            (SoundMode::Legacy, _) => (72, 42, 0.24),
            (SoundMode::Audible, "trash") => (64, 28, 0.22),
            (SoundMode::Audible, "normal") => (66, 28, 0.25),
            (SoundMode::Audible, "magic") => (66, 28, 0.27),
            (SoundMode::Audible, "rare") => (66, 28, 0.30),
            (SoundMode::Audible, "unique") => (68, 28, 0.34),
            (SoundMode::Audible, "jackpot") => (70, 28, 0.38),
            (SoundMode::Audible, _) => (66, 28, 0.28),
        };

        presets.push(SoundPreset {
            tier: tier.to_string(),
            filename: tier_filename(tier),
            label: profile.label.clone(),
            mode,
            tones: sig.tones.iter().map(|s| s.frequencies_hz.clone()).collect(),
            tone_ms,
            pause_ms,
            amplitude,
        });
    }
    presets
}

pub fn render_signature_samples(
    sig: &AudioSignature,
    sample_rate: u32,
    tone_ms: u32,
    pause_ms: u32,
    amplitude: f32,
) -> Vec<f32> {
    let lead_in = ((sample_rate as u64 * 10) / 1000) as usize;
    let tail_out = ((sample_rate as u64 * 25) / 1000) as usize;
    let default_tone_samples = ((sample_rate as u64 * tone_ms as u64) / 1000).max(1) as usize;
    let pause_samples = ((sample_rate as u64 * pause_ms as u64) / 1000) as usize;
    let fade_samples = ((sample_rate as u64 * 7) / 1000).max(1) as usize;
    let amp = if amplitude.is_finite() {
        amplitude.clamp(0.01, 0.95)
    } else {
        0.25
    };

    let mut samples = vec![0.0_f32; lead_in];

    for (idx, sym) in sig.tones.iter().enumerate() {
        let tone_samples = sym
            .duration_ms
            .map(|ms| ((sample_rate as u64 * ms as u64) / 1000).max(1) as usize)
            .unwrap_or(default_tone_samples);
        let denom = sym.frequencies_hz.len().max(1) as f32;

        for n in 0..tone_samples {
            // Smooth raised-cosine fade-in/fade-out prevents clicks and wideband splatter.
            let env = if n < fade_samples {
                0.5 * (1.0 - (PI * (n as f32) / (fade_samples as f32)).cos())
            } else if n + fade_samples >= tone_samples {
                let rem = tone_samples.saturating_sub(n);
                0.5 * (1.0 - (PI * (rem as f32) / (fade_samples as f32)).cos())
            } else {
                1.0
            };

            let mut sum = 0.0_f32;
            for &hz in &sym.frequencies_hz {
                let phase = 2.0 * PI * hz * (n as f32) / (sample_rate as f32);
                sum += phase.sin();
            }
            samples.push((sum / denom) * amp * env);
        }

        if idx + 1 < sig.tones.len() {
            samples.extend(std::iter::repeat_n(0.0_f32, pause_samples));
        }
    }

    samples.extend(std::iter::repeat_n(0.0_f32, tail_out));
    samples
}

pub fn write_mono_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<u64> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let spec = WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec)
        .with_context(|| format!("Failed to create WAV file {}", path.display()))?;

    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let i16_sample = if clamped < 0.0 {
            (clamped * 32768.0).round().clamp(-32768.0, 32767.0) as i16
        } else {
            (clamped * 32767.0).round().clamp(-32768.0, 32767.0) as i16
        };
        writer.write_sample(i16_sample)?;
    }
    writer.finalize()?;

    let bytes = fs::metadata(path)?.len();
    Ok(bytes)
}

pub fn write_sound_pack(
    config: &AppConfig,
    out_dir: &Path,
    sample_rate: u32,
    mode: SoundMode,
) -> Result<(SoundPackManifest, Vec<SoundFileInfo>)> {
    fs::create_dir_all(out_dir).with_context(|| {
        format!(
            "Failed to create sound pack directory {}",
            out_dir.display()
        )
    })?;

    let presets = build_presets(config, mode);
    let mut files = Vec::with_capacity(presets.len());

    for preset in &presets {
        let sig = AudioSignature {
            tones: preset
                .tones
                .iter()
                .map(|freqs| crate::config::ToneSymbol {
                    frequencies_hz: freqs.clone(),
                    duration_ms: None,
                })
                .collect(),
        };
        let samples = render_signature_samples(
            &sig,
            sample_rate,
            preset.tone_ms,
            preset.pause_ms,
            preset.amplitude,
        );
        let path = out_dir.join(&preset.filename);
        let bytes = write_mono_wav(&path, sample_rate, &samples)?;
        files.push(SoundFileInfo {
            preset: preset.clone(),
            path,
            bytes,
        });
    }

    let manifest = SoundPackManifest {
        sample_rate,
        mode,
        format: "wav".into(),
        files: presets,
    };
    let manifest_path = out_dir.join("sound-pack.json");
    fs::write(
        &manifest_path,
        format!("{}\n", serde_json::to_string_pretty(&manifest)?),
    )?;

    Ok((manifest, files))
}

/// Decode any WAV, MP3, or OGG audio file into mono f32 samples plus its native sample rate.
pub fn decode_audio_to_mono_f32(path: &Path) -> Result<(u32, Vec<f32>)> {
    let file = File::open(path)
        .with_context(|| format!("Failed to open audio file {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .with_context(|| format!("Unsupported or unreadable audio file {}", path.display()))?;

    let mut format = probed.format;
    let track = format
        .default_track()
        .context("Audio file contains no default audio track")?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .context("Audio track missing sample rate")?;

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .context("Failed to initialize audio codec decoder")?;

    let mut mono = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(pkt) => pkt,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => return Err(err).context("Error reading audio packet"),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(err) => return Err(err).context("Error decoding audio packet"),
        };

        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        let interleaved = buf.samples();

        for frame in interleaved.chunks(ch) {
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum / (frame.len() as f32));
        }
    }

    if mono.is_empty() {
        bail!("Decoded 0 audio samples from {}", path.display());
    }

    Ok((sample_rate, mono))
}

/// Linearly resample mono f32 audio to a target sample rate (used when embedding ultrasonic cues).
pub fn resample_linear(samples: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if src_rate == dst_rate || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = (src_rate as f64) / (dst_rate as f64);
    let out_len = ((samples.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = (i as f64) * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - (idx as f64)) as f32;
        let a = samples[idx.min(samples.len() - 1)];
        let b = samples[(idx + 1).min(samples.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// Embed a tier's ultrasonic (or audible) watermark directly onto an existing PoE2 loot filter sound.
pub fn embed_watermark(
    config: &AppConfig,
    input_path: &Path,
    tier: &str,
    mode: SoundMode,
    output_path: &Path,
    watermark_amplitude: f32,
) -> Result<u64> {
    let tier_key = tier.trim().to_lowercase();
    let profile = config
        .tiers
        .get(&tier_key)
        .with_context(|| format!("Unknown tier: {tier}"))?;

    let sig = match mode {
        SoundMode::Ultrasonic => profile
            .ultrasonic
            .clone()
            .or_else(|| default_ultrasonic_signature(&tier_key)),
        SoundMode::Audible => profile
            .audio
            .clone()
            .or_else(|| default_audible_signature(&tier_key)),
        SoundMode::Legacy => legacy_signature(&tier_key),
    }
    .with_context(|| {
        format!(
            "Tier {tier_key} has no audio signature for mode {}",
            mode.as_str()
        )
    })?;

    let target_sr = 48_000_u32;
    let (src_sr, raw_mono) = decode_audio_to_mono_f32(input_path)?;
    let mut host = resample_linear(&raw_mono, src_sr, target_sr);

    if !watermark_amplitude.is_finite() {
        bail!("Watermark amplitude must be a finite number between 0.05 and 0.60");
    }
    let wm_amp = watermark_amplitude.clamp(0.05, 0.6);
    let cue = render_signature_samples(&sig, target_sr, 68, 28, wm_amp);
    if host.len() < cue.len() {
        host.resize(cue.len(), 0.0);
    }

    // Headroom-scale host audio based on its actual peak so adding the watermark never hard-clips
    // (hard clipping creates intermodulation distortion that degrades ultrasonic SNR).
    let host_peak = host.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    let max_host_room = (0.96 - wm_amp).max(0.2);
    let host_scale = if host_peak > max_host_room {
        max_host_room / host_peak
    } else {
        0.85_f32
    };
    for (i, sample) in host.iter_mut().enumerate() {
        let wm = cue.get(i).copied().unwrap_or(0.0);
        *sample = (*sample * host_scale + wm).clamp(-0.99, 0.99);
    }

    write_mono_wav(output_path, target_sr, &host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{DetectionBand, TonePatternDetector};
    use tempfile::tempdir;

    #[test]
    fn generates_and_verifies_full_audible_and_ultrasonic_sound_packs() {
        let cfg = AppConfig::default();
        for (mode, expected_band) in [
            (SoundMode::Audible, DetectionBand::Audible),
            (SoundMode::Ultrasonic, DetectionBand::Ultrasonic),
        ] {
            let dir = tempdir().unwrap();
            let (manifest, files) = write_sound_pack(&cfg, dir.path(), 48_000, mode).unwrap();
            assert_eq!(manifest.files.len(), 6);
            assert_eq!(files.len(), 6);
            assert!(dir.path().join("sound-pack.json").exists());

            for info in files {
                assert!(info.bytes > 100);
                let (sr, samples) = decode_audio_to_mono_f32(&info.path).unwrap();
                assert_eq!(sr, 48_000);
                let mut detector = TonePatternDetector::from_config(&cfg, sr);
                let matches = detector.push(&samples);
                assert_eq!(
                    matches.len(),
                    1,
                    "generated {} ({}) must trigger exactly once",
                    info.preset.filename,
                    mode.as_str()
                );
                assert_eq!(matches[0].tier, info.preset.tier);
                assert_eq!(matches[0].band, expected_band);
            }
        }
    }

    #[test]
    fn embeds_ultrasonic_watermark_into_loud_custom_sound_and_detects_cleanly() {
        let dir = tempdir().unwrap();
        let cfg = AppConfig::default();

        // Synthesize a loud fake "Divine Orb tink" (noisy metallic chime at 900 Hz + 2800 Hz + transient).
        let sr = 44_100_u32;
        let len = (sr as usize) / 2;
        let mut tink = Vec::with_capacity(len);
        for i in 0..len {
            let t = i as f32 / sr as f32;
            let decay = (-t * 6.0).exp();
            let s = decay
                * (0.55 * (2.0 * PI * 920.0 * t).sin()
                    + 0.35 * (2.0 * PI * 2760.0 * t).sin()
                    + 0.15 * (2.0 * PI * 4120.0 * t).sin());
            tink.push(s);
        }
        let host_wav = dir.path().join("divine_tink.wav");
        write_mono_wav(&host_wav, sr, &tink).unwrap();

        let watermarked = dir.path().join("divine_watermarked.wav");
        let bytes = embed_watermark(
            &cfg,
            &host_wav,
            "jackpot",
            SoundMode::Ultrasonic,
            &watermarked,
            0.22,
        )
        .unwrap();
        assert!(bytes > 1000);

        let (out_sr, samples) = decode_audio_to_mono_f32(&watermarked).unwrap();
        assert_eq!(out_sr, 48_000);

        let mut detector = TonePatternDetector::from_config(&cfg, out_sr);
        let matches = detector.push(&samples);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].tier, "jackpot");
        assert_eq!(matches[0].band, DetectionBand::Ultrasonic);

        // Non-finite amplitude must be rejected cleanly instead of writing NaN samples.
        let bad_out = dir.path().join("bad.wav");
        assert!(
            embed_watermark(
                &cfg,
                &host_wav,
                "jackpot",
                SoundMode::Ultrasonic,
                &bad_out,
                f32::NAN,
            )
            .is_err()
        );
        assert!(!bad_out.exists());
    }
}
