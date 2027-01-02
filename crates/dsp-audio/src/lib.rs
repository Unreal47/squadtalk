use std::collections::BTreeMap;
mod speech_guard;
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use protocol::{FRAME_SAMPLES, SAMPLE_RATE};
pub use speech_guard::{SpeechGuard, SpeechGuardConfig};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DspError {
    #[error("błąd kodeka Opus: {0}")]
    Opus(#[from] opus::Error),
}

pub struct OpusEncoder {
    inner: Encoder,
}

impl OpusEncoder {
    pub fn new(bitrate_bps: i32) -> Result<Self, DspError> {
        Self::with_application(bitrate_bps, Application::Voip)
    }

    pub fn new_audio(bitrate_bps: i32) -> Result<Self, DspError> {
        Self::with_application(bitrate_bps, Application::Audio)
    }

    fn with_application(bitrate_bps: i32, app: Application) -> Result<Self, DspError> {
        let mut inner = Encoder::new(SAMPLE_RATE, Channels::Mono, app)?;
        inner.set_bitrate(Bitrate::Bits(bitrate_bps))?;
        inner.set_vbr(true)?;
        inner.set_inband_fec(true)?;
        inner.set_packet_loss_perc(10)?;
        Ok(Self { inner })
    }

    pub fn encode(
        &mut self,
        pcm: &[f32; FRAME_SAMPLES],
        out: &mut [u8],
    ) -> Result<usize, DspError> {
        Ok(self.inner.encode_float(&pcm[..], out)?)
    }
}

pub struct OpusDecoder {
    inner: Decoder,
}

impl OpusDecoder {
    pub fn new() -> Result<Self, DspError> {
        let inner = Decoder::new(SAMPLE_RATE, Channels::Mono)?;
        Ok(Self { inner })
    }

    pub fn decode(
        &mut self,
        packet: &[u8],
        out: &mut [f32; FRAME_SAMPLES],
        fec: bool,
    ) -> Result<usize, DspError> {
        Ok(self.inner.decode_float(packet, &mut out[..], fec)?)
    }

    /// Maskowanie utraconej ramki (Packet Loss Concealment)
    pub fn decode_plc(&mut self, out: &mut [f32; FRAME_SAMPLES]) -> Result<usize, DspError> {
        Ok(self.inner.decode_float(&[], &mut out[..], false)?)
    }
}

pub enum JitterPop {
    Packet(Vec<u8>),
    /// Brakuje bieżącego pakietu, ale dotarł kolejny — można odzyskać ramkę przez FEC
    MissingWithNext(Vec<u8>),
    /// Brak pakietu i sąsiada — użyj PLC
    Missing,
    /// Buforowanie wstępne lub cisza po zakończeniu wypowiedzi
    Buffering,
}

pub struct JitterBuffer {
    packets: BTreeMap<u32, Vec<u8>>,
    next_seq: Option<u32>,
    target_delay: usize,
    max_frames: usize,
    primed: bool,
    empty_streak: usize,
}

impl JitterBuffer {
    pub fn new(target_delay: usize, max_frames: usize) -> Self {
        Self {
            packets: BTreeMap::new(),
            next_seq: None,
            target_delay: target_delay.max(1),
            max_frames: max_frames.max(target_delay.max(1) + 1),
            primed: false,
            empty_streak: 0,
        }
    }

    pub fn push(&mut self, seq: u32, data: Vec<u8>) {
        match self.next_seq {
            None => {
                self.next_seq = Some(seq);
                self.packets.insert(seq, data);
            }
            Some(next) => {
                let diff = seq.wrapping_sub(next) as i32;
                if diff < 0 {
                    return;
                }
                if diff > (self.max_frames as i32) * 4 {
                    self.packets.clear();
                    self.next_seq = Some(seq);
                    self.primed = false;
                    self.empty_streak = 0;
                }
                self.packets.insert(seq, data);

                while self.packets.len() > self.max_frames {
                    let base = self.next_seq.unwrap_or(seq);
                    let oldest = self
                        .packets
                        .keys()
                        .copied()
                        .min_by_key(|k| k.wrapping_sub(base) as i32);
                    if let Some(k) = oldest {
                        self.packets.remove(&k);
                        self.next_seq = Some(k.wrapping_add(1));
                    } else {
                        break;
                    }
                }
            }
        }
    }

    pub fn pop(&mut self) -> JitterPop {
        let Some(seq) = self.next_seq else {
            return JitterPop::Buffering;
        };

        if !self.primed {
            if self.packets.len() >= self.target_delay {
                self.primed = true;
            } else {
                return JitterPop::Buffering;
            }
        }

        if let Some(pkt) = self.packets.remove(&seq) {
            self.next_seq = Some(seq.wrapping_add(1));
            self.empty_streak = 0;
            return JitterPop::Packet(pkt);
        }

        if self.packets.is_empty() {
            self.empty_streak += 1;
            // Nie zrzucaj od razu next_seq — daj szansę na łagodny powrót bez skoku
            if self.empty_streak > 12 {
                self.primed = false;
                self.next_seq = None;
                self.empty_streak = 0;
                return JitterPop::Buffering;
            }
            self.next_seq = Some(seq.wrapping_add(1));
            return JitterPop::Missing;
        }

        if let Some(next_pkt) = self.packets.get(&seq.wrapping_add(1)).cloned() {
            self.next_seq = Some(seq.wrapping_add(1));
            self.empty_streak = 0;
            return JitterPop::MissingWithNext(next_pkt);
        }

        self.next_seq = Some(seq.wrapping_add(1));
        self.empty_streak += 1;
        JitterPop::Missing
    }
}

/// Mikser z płynną rampą gainu na przestrzeni ramki, aby uniknąć trzasków
/// przy zmianie kanału, Deafen lub wejściu/wyjściu rozmówców.
pub struct FrameMixer {
    prev_gains: BTreeMap<u64, f32>,
    master_prev_gain: f32,
}

impl FrameMixer {
    pub fn new() -> Self {
        Self {
            prev_gains: BTreeMap::new(),
            master_prev_gain: 1.0,
        }
    }

    pub fn mix_frame(
        &mut self,
        out: &mut [f32; FRAME_SAMPLES],
        peers: &[(u64, &[f32; FRAME_SAMPLES], f32)],
        master_gain: f32,
    ) {
        out.fill(0.0);
        let denom = FRAME_SAMPLES.max(1) as f32;

        // Wygaszanie peerów, którzy zniknęli z bieżącej ramki (np. zmiana kanału)
        let active_ids: Vec<u64> = peers.iter().map(|(id, _, _)| *id).collect();
        self.prev_gains.retain(|id, prev| {
            if active_ids.contains(id) {
                true
            } else {
                *prev = (*prev - 0.25).max(0.0);
                *prev > 0.001
            }
        });

        for (id, samples, target_gain) in peers {
            let start_gain = *self.prev_gains.get(id).unwrap_or(&0.0);
            let end_gain = *target_gain;
            for (i, (dst, &src)) in out.iter_mut().zip(samples.iter()).enumerate() {
                let t = (i as f32 + 1.0) / denom;
                let g = start_gain + (end_gain - start_gain) * t;
                *dst += src * g;
            }
            self.prev_gains.insert(*id, end_gain);
        }

        let m_start = self.master_prev_gain;
        let m_end = master_gain;
        for (i, sample) in out.iter_mut().enumerate() {
            let t = (i as f32 + 1.0) / denom;
            let mg = m_start + (m_end - m_start) * t;
            *sample = (*sample * mg).tanh();
        }
        self.master_prev_gain = m_end;
    }
}

/// Zachowana funkcja pomocnicza dla kompatybilności wstecznej.
pub fn mix_frame(out: &mut [f32; FRAME_SAMPLES], peers: &[(&[f32; FRAME_SAMPLES], f32)]) {
    out.fill(0.0);
    for (samples, gain) in peers {
        for (dst, &src) in out.iter_mut().zip(samples.iter()) {
            *dst += src * *gain;
        }
    }
    for sample in out.iter_mut() {
        *sample = sample.tanh();
    }
}
