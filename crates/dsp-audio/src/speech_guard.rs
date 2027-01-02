use protocol::{FRAME_SAMPLES, SAMPLE_RATE};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeechGuardConfig {
    /// Siła tłumienia kliknięć/transjentów (0.0 = wyłączone, 1.0 = pełne)
    pub click_suppression: f32,
    /// Poziom zbicia tła poza mową (np. 0.08 ≈ -22 dB, 0.0 = twarde wyciszenie)
    pub noise_floor_gain: f32,
    /// Próg RMS uznawany za aktywną mowę (po HPF + NNNoiseLess)
    pub speech_rms_threshold: f32,
    /// Ile ramek (po 20 ms) trzymać otwarty tor po zakończeniu mowy
    pub hold_frames: u8,
}

impl Default for SpeechGuardConfig {
    fn default() -> Self {
        Self {
            click_suppression: 0.75,
            noise_floor_gain: 0.08,
            speech_rms_threshold: 0.015,
            hold_frames: 12, // 240 ms
        }
    }
}

/// Prosty filtr górnoprzepustowy (Biquad 2. rzędu) na dudnienie biurka.
#[derive(Debug, Clone, Copy)]
struct BiquadHpf {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BiquadHpf {
    fn new(sample_rate: f32, cutoff_hz: f32, q: f32) -> Self {
        let omega = 2.0 * std::f32::consts::PI * cutoff_hz / sample_rate;
        let sin = omega.sin();
        let cos = omega.cos();
        let alpha = sin / (2.0 * q);

        let b0 = (1.0 + cos) * 0.5;
        let b1 = -(1.0 + cos);
        let b2 = (1.0 + cos) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos;
        let a2 = 1.0 - alpha;

        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Procesor chroniący mowę: HPF + de-clicker transjentów + miękki ducking z rampą.
pub struct SpeechGuard {
    cfg: SpeechGuardConfig,
    hpf: BiquadHpf,
    env_fast: f32,
    env_slow: f32,
    prev_sample: f32,
    gate_gain: f32,
    hold_left: u8,
    transient_frames: u8,
}

impl SpeechGuard {
    pub fn new(cfg: SpeechGuardConfig) -> Self {
        let mut cfg = cfg;
        cfg.click_suppression = cfg.click_suppression.clamp(0.0, 1.0);
        cfg.noise_floor_gain = cfg.noise_floor_gain.clamp(0.0, 1.0);
        cfg.speech_rms_threshold = cfg.speech_rms_threshold.max(0.0005);

        Self {
            cfg,
            hpf: BiquadHpf::new(SAMPLE_RATE as f32, 85.0, 0.707),
            env_fast: 0.0,
            env_slow: 0.0,
            prev_sample: 0.0,
            gate_gain: 1.0,
            hold_left: 0,
            transient_frames: 0,
        }
    }

    pub fn set_config(&mut self, cfg: SpeechGuardConfig) {
        let mut c = cfg;
        c.click_suppression = c.click_suppression.clamp(0.0, 1.0);
        c.noise_floor_gain = c.noise_floor_gain.clamp(0.0, 1.0);
        c.speech_rms_threshold = c.speech_rms_threshold.max(0.0005);
        self.cfg = c;
    }

    /// Przetwarza ramkę PCM po `nnnoiseless`. Zwraca `true`, jeśli wykryto mowę.
    pub fn process_frame(&mut self, samples: &mut [f32; FRAME_SAMPLES]) -> bool {
        if self.cfg.click_suppression <= 0.0001 && self.cfg.noise_floor_gain >= 0.9999 {
            return false;
        }

        // 1. HPF + wykrywanie gwałtownych transjentów (kliknięcia / klawiatura)
        let mut sum_sq = 0.0f32;
        let mut peak_diff = 0.0f32;

        for &s in samples.iter() {
            let hp = self.hpf.process(s);
            let diff = (hp - self.prev_sample).abs();
            if diff > peak_diff {
                peak_diff = diff;
            }
            self.prev_sample = hp;

            let a = hp.abs();
            self.env_fast = self.env_fast * 0.85 + a * 0.15;
            self.env_slow = self.env_slow * 0.992 + a * 0.008;
            sum_sq += hp * hp;
        }

        let rms = (sum_sq / FRAME_SAMPLES as f32).sqrt();
        let crest_ratio = self.env_fast / (self.env_slow + 1e-5);

        // Impuls jest ostry i krótki; mowa ma wyższy RMS i stabilniejsze obwiednie
        let is_transient_spike =
            crest_ratio > 3.6 && peak_diff > 0.18 && rms < self.cfg.speech_rms_threshold * 2.2;
        if is_transient_spike {
            self.transient_frames = 2;
        } else if self.transient_frames > 0 {
            self.transient_frames -= 1;
        }

        let speech_detected = rms >= self.cfg.speech_rms_threshold && self.transient_frames == 0;
        if speech_detected {
            self.hold_left = self.cfg.hold_frames;
        } else if self.hold_left > 0 {
            self.hold_left -= 1;
        }

        let is_active = speech_detected || self.hold_left > 0;
        let mut target_gain = if is_active {
            1.0
        } else {
            self.cfg.noise_floor_gain
        };

        // Dodatkowe przytłumienie samego kliknięcia (z zachowaniem spółgłosek w mowie)
        if self.transient_frames > 0 && self.cfg.click_suppression > 0.0 {
            let click_atten = 1.0 - (0.75 * self.cfg.click_suppression);
            target_gain = target_gain.min(click_atten);
        }

        // 2. Płynna rampa po całej ramce, żeby uniknąć trzasków
        let denom = FRAME_SAMPLES.max(1) as f32;
        let start_gain = self.gate_gain;
        let end_gain = target_gain;

        for (i, s) in samples.iter_mut().enumerate() {
            let hp = self.hpf.process(*s);
            let t = (i as f32 + 1.0) / denom;
            let g = start_gain + (end_gain - start_gain) * t;
            *s = (hp * g).tanh();
        }
        self.gate_gain = end_gain;

        is_active
    }
}

#[cfg(test)]
mod tests {
    use super::{SpeechGuard, SpeechGuardConfig};
    use protocol::FRAME_SAMPLES;

    fn rms(samples: &[f32; FRAME_SAMPLES]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / FRAME_SAMPLES as f32).sqrt()
    }

    #[test]
    fn speech_guard_reduces_quiet_frame() {
        let mut guard = SpeechGuard::new(SpeechGuardConfig {
            click_suppression: 0.75,
            noise_floor_gain: 0.08,
            speech_rms_threshold: 0.015,
            hold_frames: 12,
        });
        let mut frame = [0.002_f32; FRAME_SAMPLES];

        let detected = guard.process_frame(&mut frame);

        assert!(!detected);
        assert!(rms(&frame) < 0.001);
    }

    #[test]
    fn speech_guard_preserves_loud_speech() {
        let mut guard = SpeechGuard::new(SpeechGuardConfig {
            click_suppression: 0.75,
            noise_floor_gain: 0.08,
            speech_rms_threshold: 0.015,
            hold_frames: 12,
        });
        let mut frame = [0.0_f32; FRAME_SAMPLES];
        for (index, sample) in frame.iter_mut().enumerate() {
            *sample = 0.08 * (index as f32 * 0.15).sin();
        }

        let detected = guard.process_frame(&mut frame);

        assert!(detected);
        assert!(rms(&frame) > 0.01);
    }

    #[test]
    fn disabled_speech_guard_keeps_noise() {
        let mut guard = SpeechGuard::new(SpeechGuardConfig {
            click_suppression: 0.0,
            noise_floor_gain: 1.0,
            speech_rms_threshold: 0.015,
            hold_frames: 12,
        });
        let mut frame = [0.002_f32; FRAME_SAMPLES];

        let detected = guard.process_frame(&mut frame);

        assert!(!detected);
        assert!(rms(&frame) >= 0.001);
    }
}
