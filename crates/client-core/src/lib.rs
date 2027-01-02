pub mod p2p;
pub mod screen_audio;
pub mod screen_video;
pub use screen_audio::{list_screen_audio_sources, ScreenAudioCaptureMode, ScreenAudioSource};
pub use screen_video::{
    list_screen_capture_sources, NativeScreenConfig, ScreenCaptureSource, ScreenVideoCapturer,
};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use bytes::Bytes;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use dsp_audio::{
    FrameMixer, JitterBuffer, JitterPop, OpusDecoder, OpusEncoder, SpeechGuard, SpeechGuardConfig,
};
pub use net::stats::{LinkStats, ProcessMonitor, ProcessUsage};
use nnnoiseless::DenoiseState;
use protocol::{
    ChannelInfo, ChatMessage, ChatScope, ClientControlMsg, PacketHeader, PacketType,
    ScreenFrameHeader, ServerControlMsg, ServerGroup, ServerStats, UserInfo, FRAME_SAMPLES,
    MAX_SCREEN_FRAME_BYTES, MAX_UDP_PACKET, SAMPLE_RATE, SCREEN_FRAME_HEADER_LEN,
};
use tokio::sync::{mpsc, Notify};

const PEER_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const DEFAULT_BITRATE_BPS: i32 = 64_000;
const PEER_SPEAKING_THRESHOLD: f32 = 0.012;
const VAD_HOLD_FRAMES: u8 = 15; // 300 ms podtrzymania po zakończeniu słowa
const PTT_HOLD_FRAMES: u8 = 10; // 200 ms ogona po puszczeniu klawisza PTT

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(vkey: i32) -> i16;
}

/// Globalny odczyt stanu klawisza/przycisku myszy na Windows (działa także w tle w grach).
pub fn is_ptt_key_pressed(vkey: u16) -> bool {
    if vkey == 0 {
        return false;
    }
    #[cfg(windows)]
    unsafe {
        (GetAsyncKeyState(vkey as i32) as u16 & 0x8000) != 0
    }
    #[cfg(not(windows))]
    {
        let _ = vkey;
        false
    }
}

#[derive(Debug, Clone, Default)]
pub struct AudioDevices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

pub fn list_audio_devices() -> AudioDevices {
    let host = cpal::default_host();
    let default_input = host.default_input_device().and_then(|d| d.name().ok());
    let default_output = host.default_output_device().and_then(|d| d.name().ok());

    let mut inputs = Vec::new();
    if let Ok(devs) = host.input_devices() {
        for d in devs {
            if let Ok(name) = d.name() {
                if !inputs.contains(&name) {
                    inputs.push(name);
                }
            }
        }
    }

    let mut outputs = Vec::new();
    if let Ok(devs) = host.output_devices() {
        for d in devs {
            if let Ok(name) = d.name() {
                if !outputs.contains(&name) {
                    outputs.push(name);
                }
            }
        }
    }

    AudioDevices {
        inputs,
        outputs,
        default_input,
        default_output,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfxKind {
    JoinSelf,
    LeaveSelf,
    PeerJoin,
    PeerLeave,
    MuteOn,
    MuteOff,
    DeafenOn,
    DeafenOff,
    ChatMsg,
    Alert,
    Poke,
}

#[derive(Debug, Clone)]
pub struct AutoLeveler {
    pub target_rms: f32,
    pub max_gain: f32,
    pub min_gain: f32,
    pub gain: f32,
    pub attack: f32,
    pub release: f32,
    pub floor_rms: f32,
}

impl Default for AutoLeveler {
    fn default() -> Self {
        Self {
            target_rms: 0.08,
            max_gain: 3.5,
            min_gain: 0.25,
            gain: 1.0,
            attack: 0.12,
            release: 0.02,
            floor_rms: 0.008,
        }
    }
}

impl AutoLeveler {
    pub fn process_frame(&mut self, samples: &mut [f32], gate_threshold: f32) {
        if samples.is_empty() {
            return;
        }
        let sum_sq: f32 = samples.iter().map(|s| s * s).sum();
        let rms = (sum_sq / samples.len() as f32).sqrt();
        let vad_floor = gate_threshold.clamp(0.0, 0.25);
        let active_floor = if vad_floor <= 0.0001 {
            self.floor_rms
        } else {
            vad_floor.min(self.floor_rms)
        };

        let desired_gain = if rms < active_floor {
            1.0
        } else {
            (self.target_rms / rms).clamp(self.min_gain, self.max_gain)
        };

        let coeff = if desired_gain < self.gain {
            self.attack
        } else {
            self.release
        };
        self.gain += (desired_gain - self.gain) * coeff;

        for s in samples.iter_mut() {
            let v = *s * self.gain;
            *s = if v.abs() > 0.85 {
                0.85 * v.signum() + 0.15 * (v / 0.85).tanh()
            } else {
                v
            };
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSettings {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub mic_gain: f32,
    pub master_gain: f32,
    pub vad_threshold: f32,
    pub noise_suppression: bool,
    pub ptt_enabled: bool,
    pub ptt_vkey: u16,
    pub mute_vkey: u16,
    pub deafen_vkey: u16,
    pub sfx_enabled: bool,
    pub sfx_volume: f32,
    pub sfx_scope_channel_only: bool,
    pub speech_guard_strength: f32,
    pub auto_leveling: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            mic_gain: 1.0,
            master_gain: 1.0,
            vad_threshold: 0.014,
            noise_suppression: true,
            ptt_enabled: false,
            ptt_vkey: 0x56, // klawisz 'V'
            mute_vkey: 0,
            deafen_vkey: 0,
            sfx_enabled: true,
            sfx_volume: 0.65,
            sfx_scope_channel_only: true,
            speech_guard_strength: 0.75,
            auto_leveling: false,
        }
    }
}

impl AudioSettings {
    pub fn sanitized(mut self) -> Self {
        self.input_device = self
            .input_device
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.output_device = self
            .output_device
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mic_gain = self.mic_gain.clamp(0.0, 3.0);
        self.master_gain = self.master_gain.clamp(0.0, 2.0);
        self.vad_threshold = self.vad_threshold.clamp(0.0, 0.25);
        self.sfx_volume = self.sfx_volume.clamp(0.0, 1.5);
        self.speech_guard_strength = self.speech_guard_strength.clamp(0.0, 1.0);
        if self.ptt_vkey == 0 {
            self.ptt_vkey = 0x56;
        }
        self
    }
}

pub struct ClientConfig {
    pub server_addr: String,
    pub nick: String,
    pub identity_path: PathBuf,
    pub pinned_fingerprint: Option<String>,
    pub server_password: Option<String>,
    pub initial_room_id: Option<u16>,
    pub initial_room_name: Option<String>,
    pub initial_room_password: Option<String>,
    pub initial_muted: bool,
    pub initial_deafened: bool,
    pub audio: AudioSettings,
}

struct WavStream {
    reader: std::io::BufReader<std::fs::File>,
    remaining_frames: usize,
    channels: u16,
    bits_per_sample: u16,
    audio_format: u16,
    sample_rate: u32,
    gain: f32,
    #[allow(dead_code)]
    monitor: bool,
    resample_pos: f64,
    last_sample: f32,
}
impl WavStream {
    fn open(path: &str, gain: f32, monitor: bool) -> Option<Self> {
        use std::io::Read;
        let f = std::fs::File::open(path).ok()?;
        let mut r = std::io::BufReader::new(f);
        let mut hdr = [0u8; 12];
        r.read_exact(&mut hdr).ok()?;
        if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" {
            return None;
        }
        let mut fmt = (1u16, 1u16, 48000u32, 16u16);
        loop {
            let mut ch = [0u8; 8];
            if r.read_exact(&mut ch).is_err() {
                return None;
            }
            let sz = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as usize;
            if &ch[0..4] == b"fmt " && sz >= 16 {
                let mut b = vec![0u8; sz];
                r.read_exact(&mut b).ok()?;
                fmt = (
                    u16::from_le_bytes([b[0], b[1]]),
                    u16::from_le_bytes([b[2], b[3]]),
                    u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                    u16::from_le_bytes([b[14], b[15]]),
                );
            } else if &ch[0..4] == b"data" {
                let bps = (fmt.1 as usize * fmt.3 as usize / 8).max(1);
                return Some(Self {
                    reader: r,
                    remaining_frames: sz / bps,
                    channels: fmt.1.max(1),
                    bits_per_sample: fmt.3,
                    audio_format: fmt.0,
                    sample_rate: fmt.2.max(1),
                    gain: gain.clamp(0.0, 2.0),
                    monitor,
                    resample_pos: 0.0,
                    last_sample: 0.0,
                });
            } else {
                let _ = std::io::copy(&mut (&mut r).take(sz as u64), &mut std::io::sink());
            }
        }
    }
    fn fill_queue(&mut self, q: &mut VecDeque<f32>, target_samples: usize) {
        use std::io::Read;
        let bytes_per_sample = (self.bits_per_sample as usize / 8).max(1);
        let frame_bytes = bytes_per_sample * self.channels as usize;
        let step = self.sample_rate as f64 / SAMPLE_RATE as f64;
        while q.len() < target_samples && self.remaining_frames > 0 {
            let chunk_frames = ((target_samples - q.len()) as f64 * step).ceil() as usize + 4;
            let take_frames = chunk_frames.min(self.remaining_frames);
            let mut buf = vec![0u8; take_frames * frame_bytes];
            let Ok(n) = self.reader.read(&mut buf) else {
                self.remaining_frames = 0;
                break;
            };
            if n == 0 {
                self.remaining_frames = 0;
                break;
            }
            let read_frames = n / frame_bytes;
            self.remaining_frames -= read_frames;
            let mut mono = Vec::with_capacity(read_frames);
            for f in 0..read_frames {
                let mut acc = 0.0f32;
                for c in 0..self.channels as usize {
                    let off = (f * self.channels as usize + c) * bytes_per_sample;
                    let s = if self.audio_format == 3 && bytes_per_sample == 4 {
                        f32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
                    } else if bytes_per_sample == 2 {
                        i16::from_le_bytes([buf[off], buf[off + 1]]) as f32 / 32768.0
                    } else if bytes_per_sample == 1 {
                        (buf[off] as f32 - 128.0) / 128.0
                    } else {
                        0.0
                    };
                    acc += s;
                }
                mono.push(acc / self.channels as f32);
            }
            for m in mono {
                while self.resample_pos < 1.0 && q.len() < target_samples {
                    let t = self.resample_pos as f32;
                    q.push_back((self.last_sample + (m - self.last_sample) * t) * self.gain);
                    self.resample_pos += step;
                }
                self.resample_pos -= 1.0;
                self.last_sample = m;
            }
        }
    }
}

pub enum ClientCommand {
    Disconnect,
    PlaySoundboard {
        path: String,
        gain: f32,
        monitor: bool,
    },
    StopSoundboard,
    ClaimAdmin {
        token: String,
    },
    ConfirmAdmin {
        token: String,
        operation: String,
    },
    SetUserRole {
        target_user_id: u32,
        role: protocol::ServerRole,
    },
    SaveGroup {
        group: ServerGroup,
    },
    DeleteGroup {
        group_id: String,
    },
    SetUserGroups {
        target_user_id: u32,
        group_ids: Vec<String>,
    },
    SetChannelGroups {
        room_id: u16,
        group_ids: Vec<String>,
    },
    UpdateServerSettings {
        name: String,
        max_clients: u32,
        screen_share: Option<protocol::ScreenShareSettings>,
    },
    RotateAdminToken,
    CheckServerUpdate,
    ApplyServerUpdate,
    SetMute(bool),
    SetDeafen(bool),
    SetMicTest(bool),
    Ping,
    UpdateAudioSettings(AudioSettings),
    StartScreenShare {
        share_id: u64,
        audio_mode: ScreenAudioCaptureMode,
    },
    StartNativeScreenShare {
        share_id: u64,
        source_kind: String,
        source_handle: i64,
        max_width: u32,
        max_height: u32,
        fps: u32,
        bitrate_bps: u32,
        audio_mode: ScreenAudioCaptureMode,
    },
    RequestScreenKeyframe(u32),
    SendScreenVideo {
        share_id: u64,
        sequence: u32,
        width: u16,
        height: u16,
        codec: u8,
        payload: Vec<u8>,
    },
    WatchScreenShare(Option<u32>),
    SetScreenAudioGain(f32),
    SendScreenFrame {
        share_id: u64,
        sequence: u32,
        mime: String,
        width: u32,
        height: u32,
        data_base64: String,
        has_app_audio: bool,
    },
    SendScreenAudioFrame {
        share_id: u64,
        sequence: u32,
        sample_rate: u32,
        pcm_s16le_base64: String,
    },
    StopScreenShare {
        share_id: u64,
    },
    PlaySfx(SfxKind),
    SwitchRoom {
        room_id: u16,
        password: Option<String>,
        invite_code: Option<String>,
    },
    CreateChannel {
        name: String,
        desc: String,
        password: Option<String>,
        max_users: u16,
        min_role: protocol::ServerRole,
        parent_id: Option<u16>,
        permissions: protocol::ChannelPermissions,
    },
    DeleteChannel {
        room_id: u16,
    },
    UpdateChannelPermissions {
        room_id: u16,
        permissions: protocol::ChannelPermissions,
    },
    UpdateChannel {
        room_id: u16,
        name: String,
        desc: String,
        password: Option<String>,
        max_users: u16,
        min_role: protocol::ServerRole,
        parent_id: Option<u16>,
    },
    CreateChannelInvite {
        room_id: u16,
        max_uses: u16,
        expires_in_secs: u32,
        role: protocol::ServerRole,
    },
    RevokeChannelInvite {
        code: String,
    },
    KickUser {
        target_user_id: u32,
        reason: Option<String>,
    },
    BanUser {
        target_user_id: u32,
        reason: Option<String>,
    },
    UnbanIdentity {
        identity_id: String,
    },
    WarnUser {
        target_user_id: u32,
        reason: String,
    },
    TimeoutUser {
        target_user_id: u32,
        duration_secs: u32,
        reason: String,
    },
    SetUserMuted {
        target_user_id: u32,
        muted: bool,
        reason: Option<String>,
    },
    SetUserDeafened {
        target_user_id: u32,
        deafened: bool,
        reason: Option<String>,
    },
    MoveUser {
        target_user_id: u32,
        room_id: u16,
    },
    SetPeerGain {
        sender_id: u32,
        gain: f32,
    },
    SendChat {
        scope: ChatScope,
        text: String,
        image_data_url: Option<String>,
        image_name: Option<String>,
    },
    PokeUser {
        target_user_id: u32,
        message: String,
    },
    RequestStats {
        /// Ask the server for its counters too (Owner/Administrator only).
        include_server: bool,
    },
}

#[derive(Debug, Clone)]
pub struct PeerAudioLevel {
    pub sender_id: u32,
    pub speaking: bool,
    pub level: f32,
    pub gain: f32,
}

#[derive(Debug, Clone)]
pub enum ClientEvent {
    Poked {
        from_user_id: u32,
        from_nick: String,
        message: String,
    },
    ScreenShareStarted {
        share_id: u64,
        sender_id: u32,
        sender_nick: String,
        room_id: u16,
        has_app_audio: bool,
    },
    ScreenFrame {
        share_id: u64,
        sender_id: u32,
        room_id: u16,
        sequence: u32,
        mime: String,
        width: u32,
        height: u32,
        data_base64: String,
        has_app_audio: bool,
    },
    ScreenVideoFrame {
        share_id: u64,
        sender_id: u32,
        sequence: u32,
        width: u16,
        height: u16,
        codec: u8,
        payload: Vec<u8>,
    },
    ScreenAudioFrame {
        share_id: u64,
        sender_id: u32,
        room_id: u16,
        sequence: u32,
        sample_rate: u32,
        pcm_s16le_base64: String,
    },
    ScreenShareStopped {
        share_id: u64,
        sender_id: u32,
        room_id: u16,
    },
    AudioStateChanged {
        muted: bool,
        deafened: bool,
    },
    Connected {
        server_addr: String,
        server_name: String,
        server_info: String,
        max_clients: u32,
        fingerprint: String,
        user_id: u32,
        identity_id: String,
        nick: String,
        room_id: u16,
        channels: Vec<ChannelInfo>,
        users: Vec<UserInfo>,
        groups: Vec<ServerGroup>,
        server_history: Vec<ChatMessage>,
        channel_history: Vec<ChatMessage>,
        screen_share: protocol::ScreenShareSettings,
    },
    StateUpdated {
        channels: Vec<ChannelInfo>,
        users: Vec<UserInfo>,
        groups: Vec<ServerGroup>,
        server_name: Option<String>,
        max_clients: Option<u32>,
        screen_share: Option<protocol::ScreenShareSettings>,
    },
    JoinedRoom {
        room_id: u16,
        history: Vec<ChatMessage>,
    },
    ChatMessage(ChatMessage),
    Notice(String),
    AudioLevels {
        mic_level: f32,
        mic_speaking: bool,
        peers: Vec<PeerAudioLevel>,
    },
    Quality {
        rtt_ms: u32,
        packet_loss_pct: f32,
    },
    Stats {
        link: LinkStats,
        /// `false` for servers that predate the performance panel.
        server_supported: bool,
    },
    ServerStats(ServerStats),
    AdminConfirmed {
        expires_at_ms: u64,
        operation: String,
    },
    ServerUpdate {
        current_version: String,
        latest_version: String,
        has_update: bool,
        installed: bool,
        message: String,
    },
    Error(String),
    Disconnected {
        reason: String,
        /// The link dropped without the user or the server asking for it.
        lost: bool,
    },
}

/// Server state as last received, updated by `StateDelta` messages.
#[derive(Default)]
struct StateCache {
    channels: Vec<ChannelInfo>,
    users: BTreeMap<u32, UserInfo>,
    groups: Vec<ServerGroup>,
}

impl StateCache {
    fn new(channels: Vec<ChannelInfo>, users: Vec<UserInfo>, groups: Vec<ServerGroup>) -> Self {
        let users = users.into_iter().map(|user| (user.user_id, user)).collect();
        Self {
            channels,
            users,
            groups,
        }
    }

    fn apply(
        &mut self,
        users: Vec<UserInfo>,
        removed_user_ids: Vec<u32>,
        channels: Option<Vec<ChannelInfo>>,
        groups: Option<Vec<ServerGroup>>,
    ) {
        for id in removed_user_ids {
            self.users.remove(&id);
        }
        self.users
            .extend(users.into_iter().map(|user| (user.user_id, user)));
        if let Some(channels) = channels {
            self.channels = channels;
        }
        if let Some(groups) = groups {
            self.groups = groups;
        }
    }
}

/// Incoming voice loss. Every sender numbers packets independently.
#[derive(Default)]
struct VoiceLoss {
    last_seq: HashMap<u32, u32>,
    received: u32,
    expected: u32,
}

impl VoiceLoss {
    fn record(&mut self, sender_id: u32, seq: u32) {
        let delta = match self.last_seq.insert(sender_id, seq) {
            Some(last) => seq.wrapping_sub(last),
            None => 1,
        };
        // Large jumps are reordering or a restarted sender, not loss.
        if delta < 1000 {
            self.expected = self.expected.saturating_add(delta);
        }
        self.received = self.received.saturating_add(1);
    }

    fn percent(&self) -> f32 {
        if self.expected == 0 {
            return 0.0;
        }
        let lost = self.expected.saturating_sub(self.received);
        (lost as f32 / self.expected as f32 * 100.0).clamp(0.0, 100.0)
    }
}

#[cfg(test)]
mod voice_loss_tests {
    use super::VoiceLoss;

    #[test]
    fn senders_are_counted_separately() {
        let mut loss = VoiceLoss::default();
        for (sender, seq) in [(1, 10), (2, 500), (1, 11), (2, 501)] {
            loss.record(sender, seq);
        }
        assert_eq!(loss.percent(), 0.0);
        loss.record(1, 16);
        assert_eq!(loss.percent(), 44.444447);
    }
}

struct PeerAudioState {
    jitter: JitterBuffer,
    decoder: OpusDecoder,
    gain: f32,
    last_packet: Instant,
    last_level: f32,
    last_speaking: bool,
}

struct NoiseSuppressor {
    state: Box<DenoiseState<'static>>,
    in_buf: [f32; DenoiseState::FRAME_SIZE],
    out_buf: [f32; DenoiseState::FRAME_SIZE],
}

impl NoiseSuppressor {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            in_buf: [0.0; DenoiseState::FRAME_SIZE],
            out_buf: [0.0; DenoiseState::FRAME_SIZE],
        }
    }

    fn process_frame(&mut self, samples: &mut [f32; FRAME_SAMPLES]) {
        for chunk in samples.chunks_exact_mut(DenoiseState::FRAME_SIZE) {
            for (dst, &src) in self.in_buf.iter_mut().zip(chunk.iter()) {
                *dst = src.clamp(-1.0, 1.0) * 32768.0;
            }
            self.state.process_frame(&mut self.out_buf, &self.in_buf);
            for (dst, &src) in chunk.iter_mut().zip(self.out_buf.iter()) {
                *dst = (src / 32768.0).clamp(-1.0, 1.0);
            }
        }
    }
}

fn synth_sfx(kind: SfxKind, sample_rate: u32) -> Vec<f32> {
    let (f1, f2, dur_ms) = match kind {
        SfxKind::JoinSelf => (520.0, 780.0, 110.0),
        SfxKind::LeaveSelf => (620.0, 380.0, 120.0),
        SfxKind::PeerJoin => (660.0, 880.0, 85.0),
        SfxKind::PeerLeave => (540.0, 360.0, 90.0),
        SfxKind::MuteOn => (420.0, 300.0, 75.0),
        SfxKind::MuteOff => (440.0, 620.0, 75.0),
        SfxKind::DeafenOn => (340.0, 220.0, 95.0),
        SfxKind::DeafenOff => (380.0, 560.0, 95.0),
        SfxKind::ChatMsg => (920.0, 920.0, 60.0),
        SfxKind::Alert => (260.0, 210.0, 180.0),
        SfxKind::Poke => (1180.0, 1480.0, 260.0),
    };
    let n = ((sample_rate as f32 * dur_ms) / 1000.0).max(1.0) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / n as f32;
        let env = (t * 8.0).min(1.0) * ((1.0 - t) * 5.0).min(1.0);
        let freq = f1 + (f2 - f1) * t;
        let phase = 2.0 * std::f32::consts::PI * freq * (i as f32 / sample_rate as f32);
        out.push(phase.sin() * env * 0.25);
    }
    out
}

/// Lekki resampler strumieniowy bez alokacji (działa bezpiecznie w wątkach audio).
struct StreamResampler {
    in_rate: u32,
    out_rate: u32,
    step: f64,
    pos: f64,
    prev: f32,
    initialized: bool,
}

impl StreamResampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            in_rate,
            out_rate,
            step: in_rate as f64 / out_rate as f64,
            pos: 0.0,
            prev: 0.0,
            initialized: false,
        }
    }

    #[inline]
    fn push(&mut self, sample: f32, mut emit: impl FnMut(f32)) {
        if self.in_rate == self.out_rate {
            emit(sample);
            return;
        }
        if !self.initialized {
            self.prev = sample;
            self.initialized = true;
            self.pos = 0.0;
            return;
        }
        while self.pos < 1.0 {
            let t = self.pos as f32;
            emit(self.prev + (sample - self.prev) * t);
            self.pos += self.step;
        }
        self.pos -= 1.0;
        self.prev = sample;
    }
}

fn pick_input_device(host: &cpal::Host, preferred: Option<&str>) -> Result<cpal::Device> {
    if let Some(name) = preferred.filter(|s| !s.trim().is_empty()) {
        if let Ok(mut devs) = host.input_devices() {
            if let Some(found) = devs.find(|d| d.name().ok().as_deref() == Some(name)) {
                return Ok(found);
            }
        }
    }
    host.default_input_device()
        .context("Default microphone not found")
}

fn pick_output_device(host: &cpal::Host, preferred: Option<&str>) -> Result<cpal::Device> {
    if let Some(name) = preferred.filter(|s| !s.trim().is_empty()) {
        if let Ok(mut devs) = host.output_devices() {
            if let Some(found) = devs.find(|d| d.name().ok().as_deref() == Some(name)) {
                return Ok(found);
            }
        }
    }
    host.default_output_device()
        .context("Default audio output not found")
}

pub(crate) fn open_input_stream(
    preferred: Option<&str>,
) -> Result<(Stream, rtrb::Consumer<f32>, String, u32)> {
    let host = cpal::default_host();
    let device = pick_input_device(&host, preferred)?;
    let dev_name = device.name().unwrap_or_else(|_| "Microphone".into());
    let supported = device
        .default_input_config()
        .context("Failed to read microphone configuration")?;

    let in_rate = supported.sample_rate().0;
    let in_channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let stream_cfg: StreamConfig = supported.into();

    let (mut mic_tx, mic_rx) = rtrb::RingBuffer::<f32>::new(FRAME_SAMPLES * 24);
    let mut resampler = StreamResampler::new(in_rate, SAMPLE_RATE);

    let err_fn = |err| eprintln!("Audio input error: {err}");

    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            &stream_cfg,
            move |data: &[f32], _| {
                for frame in data.chunks(in_channels) {
                    let mono = frame.iter().copied().sum::<f32>() / frame.len() as f32;
                    resampler.push(mono, |s| {
                        let _ = mic_tx.push(s);
                    });
                }
            },
            err_fn,
            None,
        )?,
        SampleFormat::I16 => device.build_input_stream(
            &stream_cfg,
            move |data: &[i16], _| {
                for frame in data.chunks(in_channels) {
                    let sum: f32 = frame.iter().map(|&s| s as f32 / 32768.0).sum();
                    let mono = sum / frame.len() as f32;
                    resampler.push(mono, |s| {
                        let _ = mic_tx.push(s);
                    });
                }
            },
            err_fn,
            None,
        )?,
        SampleFormat::U16 => device.build_input_stream(
            &stream_cfg,
            move |data: &[u16], _| {
                for frame in data.chunks(in_channels) {
                    let sum: f32 = frame.iter().map(|&s| (s as f32 - 32768.0) / 32768.0).sum();
                    let mono = sum / frame.len() as f32;
                    resampler.push(mono, |s| {
                        let _ = mic_tx.push(s);
                    });
                }
            },
            err_fn,
            None,
        )?,
        SampleFormat::I32 => device.build_input_stream(
            &stream_cfg,
            move |data: &[i32], _| {
                for frame in data.chunks(in_channels) {
                    let sum: f32 = frame
                        .iter()
                        .map(|&s| (s as f64 / 2_147_483_648.0) as f32)
                        .sum();
                    let mono = sum / frame.len() as f32;
                    resampler.push(mono, |s| {
                        let _ = mic_tx.push(s);
                    });
                }
            },
            err_fn,
            None,
        )?,
        other => bail!("Unsupported microphone sample format: {other:?}"),
    };

    Ok((stream, mic_rx, dev_name, in_rate))
}

pub(crate) fn open_output_stream(
    preferred: Option<&str>,
) -> Result<(Stream, rtrb::Producer<f32>, StreamResampler, String, u32)> {
    let host = cpal::default_host();
    let device = pick_output_device(&host, preferred)?;
    let dev_name = device.name().unwrap_or_else(|_| "Audio output".into());
    let supported = device
        .default_output_config()
        .context("Failed to read audio output configuration")?;

    let out_rate = supported.sample_rate().0;
    let out_channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let stream_cfg: StreamConfig = supported.into();

    let buf_capacity = ((out_rate as usize / 50) * 24).max(FRAME_SAMPLES * 24);
    let (spk_tx, mut spk_rx) = rtrb::RingBuffer::<f32>::new(buf_capacity);
    let out_resampler = StreamResampler::new(SAMPLE_RATE, out_rate);
    let err_fn = |err| eprintln!("Audio output error: {err}");

    let stream = match sample_format {
        SampleFormat::F32 => {
            let mut last_sample = 0.0f32;
            device.build_output_stream(
                &stream_cfg,
                move |data: &mut [f32], _| {
                    for frame in data.chunks_mut(out_channels) {
                        let sample = match spk_rx.pop() {
                            Ok(s) => {
                                last_sample = s.clamp(-1.0, 1.0);
                                last_sample
                            }
                            Err(_) => {
                                last_sample *= 0.85;
                                if last_sample.abs() < 1e-4 {
                                    last_sample = 0.0;
                                }
                                last_sample
                            }
                        };
                        for ch in frame {
                            *ch = sample;
                        }
                    }
                },
                err_fn,
                None,
            )?
        }
        SampleFormat::I16 => device.build_output_stream(
            &stream_cfg,
            move |data: &mut [i16], _| {
                for frame in data.chunks_mut(out_channels) {
                    let s = spk_rx.pop().unwrap_or(0.0).clamp(-1.0, 1.0);
                    let sample = (s * 32767.0) as i16;
                    for ch in frame {
                        *ch = sample;
                    }
                }
            },
            err_fn,
            None,
        )?,
        SampleFormat::U16 => device.build_output_stream(
            &stream_cfg,
            move |data: &mut [u16], _| {
                for frame in data.chunks_mut(out_channels) {
                    let s = spk_rx.pop().unwrap_or(0.0).clamp(-1.0, 1.0);
                    let sample = ((s * 0.5 + 0.5) * 65535.0) as u16;
                    for ch in frame {
                        *ch = sample;
                    }
                }
            },
            err_fn,
            None,
        )?,
        SampleFormat::I32 => device.build_output_stream(
            &stream_cfg,
            move |data: &mut [i32], _| {
                for frame in data.chunks_mut(out_channels) {
                    let s = spk_rx.pop().unwrap_or(0.0).clamp(-1.0, 1.0) as f64;
                    let sample = (s * 2_147_483_647.0) as i32;
                    for ch in frame {
                        *ch = sample;
                    }
                }
            },
            err_fn,
            None,
        )?,
        other => bail!("Unsupported audio output sample format: {other:?}"),
    };

    Ok((stream, spk_tx, out_resampler, dev_name, out_rate))
}

fn rms_level(frame: &[f32; FRAME_SAMPLES]) -> f32 {
    let sum_sq: f32 = frame.iter().map(|s| s * s).sum();
    (sum_sq / FRAME_SAMPLES as f32).sqrt().clamp(0.0, 1.0)
}

async fn resolve_addr(input: &str) -> Result<SocketAddr> {
    if let Ok(addr) = input.trim().parse::<SocketAddr>() {
        return Ok(addr);
    }
    let mut addrs = tokio::net::lookup_host(input.trim())
        .await
        .context("Failed to resolve server address (format: IP:PORT or domain:PORT)")?;
    addrs
        .next()
        .context("Provided address did not resolve to any IP")
}

pub async fn run_voice_client(cfg: ClientConfig) -> Result<()> {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();

    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        let _ = cmd_tx.send(ClientCommand::Disconnect);
    });

    tokio::spawn(async move {
        while let Some(ev) = event_rx.recv().await {
            match ev {
                ClientEvent::Connected {
                    server_addr,
                    server_name: _,
                    server_info: _,
                    max_clients: _,
                    fingerprint,
                    user_id,
                    identity_id,
                    nick,
                    room_id,
                    ..
                } => {
                    println!(
                        "Connected to {server_addr} as {nick} (#{user_id}, key:{identity_id}, room {room_id})"
                    );
                    println!("Odcisk TLS: {fingerprint}");
                }
                ClientEvent::Notice(text) => println!("[*] {text}"),
                ClientEvent::ChatMessage(m) => println!("[CHAT {}] {}", m.sender_nick, m.text),
                ClientEvent::Error(err) => eprintln!("[!] {err}"),
                ClientEvent::Disconnected { reason, .. } => println!("Disconnected: {reason}"),
                _ => {}
            }
        }
    });

    run_voice_session(cfg, cmd_rx, event_tx).await
}

pub async fn run_voice_session(
    cfg: ClientConfig,
    mut cmd_rx: mpsc::UnboundedReceiver<ClientCommand>,
    event_tx: mpsc::UnboundedSender<ClientEvent>,
) -> Result<()> {
    let identity = net::ClientIdentity::load_or_create(&cfg.identity_path)
        .context("Failed to load or create Ed25519 identity key")?;

    let server_addr = resolve_addr(&cfg.server_addr).await?;
    let pinned_fp = match cfg.pinned_fingerprint.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => Some(net::parse_fingerprint(s)?),
        _ => None,
    };

    let mut audio = cfg.audio.sanitized();

    let (mut in_stream, mut mic_rx, in_name, in_rate) =
        open_input_stream(audio.input_device.as_deref())?;
    let (mut out_stream, mut spk_tx, mut out_resampler, out_name, out_rate) =
        open_output_stream(audio.output_device.as_deref())?;

    let (endpoint, conn, fingerprint) = net::connect_quic(server_addr, pinned_fp).await?;
    let (mut ctrl_send, mut ctrl_recv) =
        tokio::time::timeout(Duration::from_secs(10), conn.accept_bi())
            .await
            .context("Timed out waiting for server stream.")??;

    // 1) Wyzwanie Ed25519
    let challenge_hex = match tokio::time::timeout(
        Duration::from_secs(10),
        net::recv_control::<ServerControlMsg>(&mut ctrl_recv),
    )
    .await
    .context("Timed out waiting for server challenge.")??
    {
        ServerControlMsg::AuthChallenge { challenge_hex } => challenge_hex,
        ServerControlMsg::Error { message } => bail!("{message}"),
        other => bail!("Unexpected message before login: {other:?}"),
    };

    let signature_hex = identity.sign_challenge(&challenge_hex)?;

    let mut muted = cfg.initial_muted;
    let mut prev_mute_down = false;
    let mut prev_deafen_down = false;
    let mut pre_deafen_muted = muted;
    let mut deafened = cfg.initial_deafened;

    net::send_control(
        &mut ctrl_send,
        &ClientControlMsg::Hello {
            nick: cfg.nick,
            public_key_hex: identity.public_key_hex,
            signature_hex,
            muted,
            deafened,
            password: cfg.server_password.clone(),
            supports_delta: true,
            initial_room_id: cfg.initial_room_id,
            initial_room_name: cfg.initial_room_name,
            initial_room_password: cfg.initial_room_password,
        },
    )
    .await?;

    let welcome = tokio::time::timeout(
        Duration::from_secs(10),
        net::recv_control::<ServerControlMsg>(&mut ctrl_recv),
    )
    .await
    .context("Timed out waiting for server response.")??;

    let connected_at = Instant::now();
    // Kept so that `StateDelta` can be applied and reported as a full state.
    let (my_user_id, my_nick, mut current_room, server_has_stats, mut state_cache) = match welcome {
        ServerControlMsg::Welcome {
            user_id,
            identity_id,
            nick,
            server_name,
            server_info,
            max_clients,
            room_id,
            channels,
            users,
            groups,
            server_history,
            channel_history,
            screen_share,
            supports_stats,
        } => {
            let state_cache = StateCache::new(channels.clone(), users.clone(), groups.clone());
            let _ = event_tx.send(ClientEvent::Connected {
                server_addr: cfg.server_addr.clone(),
                server_name,
                server_info,
                max_clients,
                fingerprint,
                user_id,
                identity_id,
                nick: nick.clone(),
                room_id,
                channels,
                users,
                groups,
                server_history,
                channel_history,
                screen_share,
            });
            (user_id, nick, room_id, supports_stats, state_cache)
        }
        ServerControlMsg::Error { message } => bail!("{message}"),
        other => bail!("Unexpected server welcome response: {other:?}"),
    };

    let _ = event_tx.send(ClientEvent::Notice(format!(
        "Audio: IN \"{in_name}\" ({in_rate} Hz) · OUT \"{out_name}\" ({out_rate} Hz)"
    )));

    let (out_ctrl_tx, mut out_ctrl_rx) = mpsc::unbounded_channel::<ClientControlMsg>();
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = out_ctrl_rx.recv().await {
            if net::send_control(&mut ctrl_send, &msg).await.is_err() {
                break;
            }
        }
        let _ = ctrl_send.finish();
    });

    let (in_ctrl_tx, mut in_ctrl_rx) = mpsc::unbounded_channel::<ServerControlMsg>();
    let reader_task = tokio::spawn(async move {
        while let Ok(msg) = net::recv_control::<ServerControlMsg>(&mut ctrl_recv).await {
            if in_ctrl_tx.send(msg).is_err() {
                break;
            }
        }
    });

    // Dedicated QUIC uni-stream channel for low-latency screen video (keyframe-preserving bounded queue).
    let latest_video_out: Arc<(Mutex<VecDeque<Vec<u8>>>, Notify)> =
        Arc::new((Mutex::new(VecDeque::with_capacity(6)), Notify::new()));
    let video_tx_conn = conn.clone();
    let video_tx_slot = Arc::clone(&latest_video_out);
    let video_tx_task = tokio::spawn(async move {
        loop {
            video_tx_slot.1.notified().await;
            loop {
                let next = video_tx_slot
                    .0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front();
                let Some(packet) = next else {
                    break;
                };
                let Ok(mut uni) = video_tx_conn.open_uni().await else {
                    return;
                };
                let res = tokio::time::timeout(Duration::from_secs(3), async {
                    uni.write_all(&packet).await?;
                    uni.finish()?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
                if res.is_err() && video_tx_conn.close_reason().is_some() {
                    return;
                }
            }
        }
    });

    let uni_rx_conn = conn.clone();
    let uni_ev_tx = event_tx.clone();
    let uni_rx_task = tokio::spawn(async move {
        while let Ok(mut uni) = uni_rx_conn.accept_uni().await {
            let mut hdr_buf = [0u8; SCREEN_FRAME_HEADER_LEN];
            if tokio::time::timeout(Duration::from_secs(5), uni.read_exact(&mut hdr_buf))
                .await
                .is_err()
            {
                continue;
            }
            let Some(hdr) = ScreenFrameHeader::decode(&hdr_buf) else {
                continue;
            };
            let mut payload = vec![0u8; hdr.payload_len as usize];
            if tokio::time::timeout(Duration::from_secs(5), uni.read_exact(&mut payload))
                .await
                .is_err()
            {
                continue;
            }
            let _ = uni_ev_tx.send(ClientEvent::ScreenVideoFrame {
                share_id: hdr.share_id,
                sender_id: hdr.sender_id,
                sequence: hdr.sequence,
                width: hdr.width,
                height: hdr.height,
                codec: hdr.codec,
                payload,
            });
        }
    });

    in_stream.play()?;
    out_stream.play()?;

    let mut encoder = OpusEncoder::new(DEFAULT_BITRATE_BPS)?;
    let mut screen_audio_encoder = OpusEncoder::new_audio(96_000)?;
    let mut screen_audio_capturer: Option<screen_audio::ScreenAudioCapturer> = None;
    let mut screen_video_capturer: Option<screen_video::ScreenVideoCapturer> = None;
    let (native_screen_ended_tx, mut native_screen_ended_rx) = mpsc::unbounded_channel::<u64>();
    let mut screen_audio_pcm = [0.0f32; FRAME_SAMPLES];
    let mut screen_audio_seq: u32 = 0;
    let mut screen_audio_ts: u32 = 0;
    let mut screen_audio_silent_streak: u8 = 0;
    let mut watching_screen_sender: Option<u32> = None;
    let mut screen_audio_gain: f32 = 1.0;
    let mut screen_audio_peer: Option<(u32, PeerAudioState)> = None;
    let mut ns = NoiseSuppressor::new();
    let mut mixer = FrameMixer::new();
    let mut speech_guard = SpeechGuard::new(SpeechGuardConfig::default());
    let mut sfx_queue: VecDeque<f32> = VecDeque::new();
    let mut sb_stream: Option<SoundboardStream> = None;
    let mut sb_tx_queue: VecDeque<f32> = VecDeque::new();
    let mut sb_mon_queue: VecDeque<f32> = VecDeque::new();
    let mut sb_monitor = false;
    let mut loopback_queue: VecDeque<f32> = VecDeque::new();
    let mut mic_test_enabled = false;
    let mut auto_leveler = AutoLeveler::default();
    let mut peers: HashMap<u32, PeerAudioState> = HashMap::new();
    let mut saved_gains: HashMap<u32, f32> = HashMap::new();

    if audio.sfx_enabled && audio.sfx_volume > 0.0 {
        sfx_queue.extend(synth_sfx(SfxKind::JoinSelf, SAMPLE_RATE));
    }

    let mut seq: u32 = 0;
    let mut timestamp: u32 = 0;
    let mut ui_tick: u32 = 0;
    let mut ping_nonce: u64 = 0;
    let mut quality_rtt_ms: u32 = 0;
    let mut voice_loss = VoiceLoss::default();
    let mut latest_mic_level: f32 = 0.0;
    let mut tx_hold_frames: u8 = 0;
    let mut sfx_gain_current: f32 = if audio.sfx_enabled {
        audio.sfx_volume
    } else {
        0.0
    };

    let mut pcm_in = [0.0f32; FRAME_SAMPLES];
    let mut mixed = [0.0f32; FRAME_SAMPLES];
    let mut opus_buf = [0u8; MAX_UDP_PACKET];
    let mut wire_buf = [0u8; MAX_UDP_PACKET];

    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let mut disconnect_reason = format!("Disconnected ({my_nick}).");
    let mut connection_lost = false;

    loop {
        tokio::select! {
            cmd_opt = cmd_rx.recv() => {
                let Some(cmd) = cmd_opt else {
                    break;
                };
                match cmd {
                    ClientCommand::PlaySoundboard { path, gain, monitor } => {
                        sb_tx_queue.clear();
                        sb_mon_queue.clear();
                        sb_monitor = monitor;
                        sb_stream = SoundboardStream::open(&path, gain, SAMPLE_RATE);
                    }
                    ClientCommand::StopSoundboard => {
                        sb_stream = None;
                        sb_tx_queue.clear();
                        sb_mon_queue.clear();
                        sb_monitor = false;
                    }
                    ClientCommand::Disconnect => {
                        disconnect_reason = "Disconnected by user.".to_string();
                        break;
                    }
                    ClientCommand::ClaimAdmin { token } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::ClaimAdmin { token });
                    }
                    ClientCommand::ConfirmAdmin { token, operation } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::ConfirmAdmin { token, operation });
                    }
                    ClientCommand::SetUserRole { target_user_id, role } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetUserRole {
                            target_user_id,
                            role,
                        });
                    }
                    ClientCommand::SaveGroup { group } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SaveGroup { group });
                    }
                    ClientCommand::DeleteGroup { group_id } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::DeleteGroup { group_id });
                    }
                    ClientCommand::SetUserGroups { target_user_id, group_ids } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetUserGroups { target_user_id, group_ids });
                    }
                    ClientCommand::SetChannelGroups { room_id, group_ids } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetChannelGroups { room_id, group_ids });
                    }
                    ClientCommand::RotateAdminToken => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::RotateAdminToken);
                    }
                    ClientCommand::RequestStats { include_server } => {
                        let _ = event_tx.send(ClientEvent::Stats {
                            link: LinkStats::from_connection(&conn, connected_at.elapsed()),
                            server_supported: server_has_stats,
                        });
                        if include_server && server_has_stats {
                            let _ = out_ctrl_tx.send(ClientControlMsg::GetServerStats);
                        }
                    }
                    ClientCommand::CheckServerUpdate => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::CheckServerUpdate);
                    }
                    ClientCommand::ApplyServerUpdate => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::ApplyServerUpdate);
                    }
                    ClientCommand::SetMute(val) => {
                        muted = val;
                        if muted {
                            latest_mic_level = 0.0;
                            tx_hold_frames = 0;
                        }
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetStatus { muted, deafened });
                    }
                    ClientCommand::SetDeafen(val) => {
                        deafened = val;
                        if deafened {
                            latest_mic_level = 0.0;
                            tx_hold_frames = 0;
                        }
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetStatus { muted, deafened });
                    }
                    ClientCommand::Ping => {
                        ping_nonce = ping_nonce.wrapping_add(1);
                        let sent_at_ms = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64;
                        let _ = out_ctrl_tx.send(ClientControlMsg::Ping {
                            nonce: ping_nonce,
                            sent_at_ms,
                        });
                    }
                    ClientCommand::PlaySfx(kind) => {
                        if audio.sfx_enabled && audio.sfx_volume > 0.0 {
                            if sfx_queue.len() < SAMPLE_RATE as usize * 2 {
                                sfx_queue.extend(synth_sfx(kind, SAMPLE_RATE));
                            }
                        }
                    }
                    ClientCommand::SetMicTest(enabled) => {
                        mic_test_enabled = enabled && !deafened;
                        if !mic_test_enabled { loopback_queue.clear(); }
                    }
                    ClientCommand::UpdateAudioSettings(raw_new) => {
                        let new_audio = raw_new.sanitized();

                        if new_audio.input_device != audio.input_device {
                            match open_input_stream(new_audio.input_device.as_deref()) {
                                Ok((new_stream, new_rx, dev_name, dev_rate)) => {
                                    if let Err(err) = new_stream.play() {
                                        let _ = event_tx.send(ClientEvent::Error(format!(
                                            "Failed to start microphone: {err}"
                                        )));
                                    } else {
                                        drop(in_stream);
                                        in_stream = new_stream;
                                        mic_rx = new_rx;
                                        let _ = event_tx.send(ClientEvent::Notice(format!(
                                            "Switched microphone: \"{dev_name}\" ({dev_rate} Hz)"
                                        )));
                                    }
                                }
                                Err(err) => {
                                    let _ = event_tx.send(ClientEvent::Error(format!(
                                        "Error switching microphone: {err}"
                                    )));
                                }
                            }
                        }

                        if new_audio.output_device != audio.output_device {
                            match open_output_stream(new_audio.output_device.as_deref()) {
                                Ok((new_stream, new_tx, new_resampler, dev_name, dev_rate)) => {
                                    if let Err(err) = new_stream.play() {
                                        let _ = event_tx.send(ClientEvent::Error(format!(
                                            "Failed to start audio output: {err}"
                                        )));
                                    } else {
                                        drop(out_stream);
                                        out_stream = new_stream;
                                        spk_tx = new_tx;
                                        out_resampler = new_resampler;
                                        let _ = event_tx.send(ClientEvent::Notice(format!(
                                            "Switched audio output: \"{dev_name}\" ({dev_rate} Hz)"
                                        )));
                                    }
                                }
                                Err(err) => {
                                    let _ = event_tx.send(ClientEvent::Error(format!(
                                        "Error switching audio output: {err}"
                                    )));
                                }
                            }
                        }

                        if new_audio.ptt_enabled != audio.ptt_enabled {
                            tx_hold_frames = 0;
                        }
                        audio = new_audio;
                        speech_guard.set_config(SpeechGuardConfig {
                            click_suppression: audio.speech_guard_strength,
                            noise_floor_gain: if audio.speech_guard_strength <= 0.01 { 1.0 } else { 0.08 },
                            speech_rms_threshold: audio.vad_threshold.max(0.008),
                            hold_frames: 12,
                        });
                    }
                    ClientCommand::StartScreenShare {
                        share_id,
                        audio_mode,
                    } => {
                        screen_video_capturer = None;
                        screen_audio_capturer = None;
                        let mut has_app_audio = false;
                        if audio_mode.captures_audio() {
                            match screen_audio::ScreenAudioCapturer::start(audio_mode) {
                                Ok(cap) => {
                                    has_app_audio = cap.is_some();
                                    screen_audio_capturer = cap;
                                    screen_audio_silent_streak = 0;
                                }
                                Err(err) => {
                                    let _ = event_tx.send(ClientEvent::Error(format!(
                                        "Screen audio capture unavailable: {err}"
                                    )));
                                }
                            }
                        }
                        let _ = out_ctrl_tx.send(ClientControlMsg::StartScreenShare {
                            share_id,
                            has_app_audio,
                        });
                    }
                    ClientCommand::StartNativeScreenShare {
                        share_id,
                        source_kind,
                        source_handle,
                        max_width,
                        max_height,
                        fps,
                        bitrate_bps,
                        audio_mode,
                    } => {
                        screen_video_capturer = None;
                        screen_audio_capturer = None;
                        latest_video_out.0.lock().unwrap_or_else(|e| e.into_inner()).clear();

                        let mut has_app_audio = false;
                        if audio_mode.captures_audio() {
                            match screen_audio::ScreenAudioCapturer::start(audio_mode) {
                                Ok(cap) => {
                                    has_app_audio = cap.is_some();
                                    screen_audio_capturer = cap;
                                    screen_audio_silent_streak = 0;
                                }
                                Err(err) => {
                                    let _ = event_tx.send(ClientEvent::Error(format!(
                                        "Screen audio capture unavailable: {err}"
                                    )));
                                }
                            }
                        }

                        match screen_video::ScreenVideoCapturer::start(
                            NativeScreenConfig {
                                share_id,
                                sender_id: my_user_id,
                                source_kind,
                                source_handle,
                                max_width,
                                max_height,
                                fps,
                                bitrate_bps,
                            },
                            Arc::clone(&latest_video_out),
                            event_tx.clone(),
                            Some(native_screen_ended_tx.clone()),
                        ) {
                            Ok(vcap) => {
                                screen_video_capturer = Some(vcap);
                                let _ = out_ctrl_tx.send(ClientControlMsg::StartScreenShare {
                                    share_id,
                                    has_app_audio,
                                });
                            }
                            Err(err) => {
                                screen_audio_capturer = None;
                                let _ = event_tx.send(ClientEvent::Error(format!(
                                    "Native screen capture failed: {err}"
                                )));
                            }
                        }
                    }
                    ClientCommand::RequestScreenKeyframe(target_user_id) => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::RequestScreenKeyframe {
                            target_user_id,
                        });
                    }
                    ClientCommand::SendScreenVideo {
                        share_id,
                        sequence,
                        width,
                        height,
                        codec,
                        payload,
                    } => {
                        if !payload.is_empty() && payload.len() <= MAX_SCREEN_FRAME_BYTES {
                            let hdr = ScreenFrameHeader {
                                share_id,
                                sender_id: my_user_id,
                                sequence,
                                width,
                                height,
                                codec,
                                payload_len: payload.len() as u32,
                            };
                            let mut packet =
                                Vec::with_capacity(SCREEN_FRAME_HEADER_LEN + payload.len());
                            let mut hdr_bytes = [0u8; SCREEN_FRAME_HEADER_LEN];
                            hdr.encode(&mut hdr_bytes);
                            packet.extend_from_slice(&hdr_bytes);
                            packet.extend_from_slice(&payload);
                            let mut q = latest_video_out.0.lock().unwrap_or_else(|e| e.into_inner());
                            q.clear();
                            q.push_back(packet);
                            drop(q);
                            latest_video_out.1.notify_one();
                        }
                    }
                    ClientCommand::WatchScreenShare(sender_id) => {
                        if watching_screen_sender != sender_id {
                            watching_screen_sender = sender_id;
                            screen_audio_peer = None;
                        }
                    }
                    ClientCommand::SetScreenAudioGain(gain) => {
                        screen_audio_gain = gain.clamp(0.0, 2.0);
                        if let Some((_, peer)) = screen_audio_peer.as_mut() {
                            peer.gain = screen_audio_gain;
                        }
                    }
                    ClientCommand::SendScreenFrame { share_id, sequence, mime, width, height, data_base64, has_app_audio } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SendScreenFrame {
                            share_id, sequence, mime, width, height, data_base64, has_app_audio,
                        });
                    }
                    ClientCommand::SendScreenAudioFrame { share_id, sequence, sample_rate, pcm_s16le_base64 } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SendScreenAudioFrame {
                            share_id, sequence, sample_rate, pcm_s16le_base64,
                        });
                    }
                    ClientCommand::StopScreenShare { share_id } => {
                        screen_video_capturer = None;
                        screen_audio_capturer = None;
                        latest_video_out.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
                        let _ = out_ctrl_tx.send(ClientControlMsg::StopScreenShare { share_id });
                    }
                    ClientCommand::SwitchRoom { room_id, password, invite_code } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SwitchRoom { room_id, password, invite_code });
                    }
                    ClientCommand::CreateChannel { name, desc, password, max_users, min_role, parent_id, permissions } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::CreateChannel {
                            name, desc, password, max_users, min_role, parent_id, permissions,
                        });
                    }
                    ClientCommand::DeleteChannel { room_id } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::DeleteChannel { room_id });
                    }
                    ClientCommand::UpdateChannelPermissions { room_id, permissions } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::UpdateChannelPermissions {
                            room_id,
                            permissions,
                        });
                    }
                    ClientCommand::UpdateChannel { room_id, name, desc, password, max_users, min_role, parent_id } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::UpdateChannel {
                            room_id, name, desc, password, max_users, min_role, parent_id,
                        });
                    }
                    ClientCommand::UpdateServerSettings { name, max_clients, screen_share } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::UpdateServerSettings {
                            name,
                            max_clients,
                            screen_share,
                        });
                    }
                    ClientCommand::CreateChannelInvite { room_id, max_uses, expires_in_secs, role } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::CreateChannelInvite {
                            room_id, max_uses, expires_in_secs, role,
                        });
                    }
                    ClientCommand::RevokeChannelInvite { code } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::RevokeChannelInvite { code });
                    }
                    ClientCommand::KickUser { target_user_id, reason } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::KickUser {
                            target_user_id,
                            reason,
                        });
                    }
                    ClientCommand::BanUser { target_user_id, reason } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::BanUser {
                            target_user_id,
                            reason,
                        });
                    }
                    ClientCommand::UnbanIdentity { identity_id } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::UnbanIdentity { identity_id });
                    }
                    ClientCommand::WarnUser { target_user_id, reason } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::WarnUser { target_user_id, reason });
                    }
                    ClientCommand::TimeoutUser { target_user_id, duration_secs, reason } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::TimeoutUser { target_user_id, duration_secs, reason });
                    }
                    ClientCommand::SetUserMuted { target_user_id, muted, reason } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetUserMuted { target_user_id, muted, reason });
                    }
                    ClientCommand::SetUserDeafened { target_user_id, deafened, reason } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SetUserDeafened { target_user_id, deafened, reason });
                    }
                    ClientCommand::MoveUser { target_user_id, room_id } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::MoveUser {
                            target_user_id,
                            room_id,
                        });
                    }
                    ClientCommand::SetPeerGain { sender_id, gain } => {
                        let g = gain.clamp(0.0, 2.0);
                        saved_gains.insert(sender_id, g);
                        if let Some(peer) = peers.get_mut(&sender_id) {
                            peer.gain = g;
                        }
                    }
                    ClientCommand::SendChat { scope, text, image_data_url, image_name } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::SendChat {
                            scope, text, image_data_url, image_name,
                        });
                    }
                    ClientCommand::PokeUser { target_user_id, message } => {
                        let _ = out_ctrl_tx.send(ClientControlMsg::PokeUser {
                            target_user_id, message,
                        });
                    }
                }
            }
            Some(ended_share_id) = native_screen_ended_rx.recv() => {
                if screen_video_capturer.as_ref().is_some_and(|c| c.share_id() == ended_share_id) {
                    screen_video_capturer = None;
                    screen_audio_capturer = None;
                    latest_video_out.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    let _ = out_ctrl_tx.send(ClientControlMsg::StopScreenShare { share_id: ended_share_id });
                    let _ = event_tx.send(ClientEvent::ScreenShareStopped {
                        share_id: ended_share_id,
                        sender_id: my_user_id,
                        room_id: current_room,
                    });
                }
            }
            ctrl_opt = in_ctrl_rx.recv() => {
                let Some(msg) = ctrl_opt else {
                    disconnect_reason = "Connection to server ended.".to_string();
                    connection_lost = true;
                    break;
                };
                match msg {
                    ServerControlMsg::AuthChallenge { .. } | ServerControlMsg::Welcome { .. } => {}
                    ServerControlMsg::Poked { from_user_id, from_nick, message } => {
                        let _ = event_tx.send(ClientEvent::Poked { from_user_id, from_nick, message });
                    }
                    ServerControlMsg::ScreenShareStarted { share_id, sender_id, sender_nick, room_id, has_app_audio } => {
                        let _ = event_tx.send(ClientEvent::ScreenShareStarted {
                            share_id, sender_id, sender_nick, room_id, has_app_audio,
                        });
                    }
                    ServerControlMsg::ScreenFrame { share_id, sender_id, room_id, sequence, mime, width, height, data_base64, has_app_audio } => {
                        let _ = event_tx.send(ClientEvent::ScreenFrame {
                            share_id, sender_id, room_id, sequence, mime, width, height, data_base64, has_app_audio,
                        });
                    }
                    ServerControlMsg::ScreenAudioFrame { share_id, sender_id, room_id, sequence, sample_rate, pcm_s16le_base64 } => {
                        let _ = event_tx.send(ClientEvent::ScreenAudioFrame {
                            share_id, sender_id, room_id, sequence, sample_rate, pcm_s16le_base64,
                        });
                    }
                    ServerControlMsg::ScreenShareStopped { share_id, sender_id, room_id } => {
                        let _ = event_tx.send(ClientEvent::ScreenShareStopped {
                            share_id, sender_id, room_id,
                        });
                    }
                    ServerControlMsg::ScreenKeyframeRequested { .. } => {
                        if let Some(cap) = screen_video_capturer.as_ref() {
                            cap.force_keyframe();
                        }
                    }
                    ServerControlMsg::ServerStats { stats } => {
                        let _ = event_tx.send(ClientEvent::ServerStats(stats));
                    }
                    ServerControlMsg::Pong { nonce, sent_at_ms } => {
                        let now_ms = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64;
                        if nonce == ping_nonce {
                            quality_rtt_ms = now_ms.saturating_sub(sent_at_ms).min(u32::MAX as u64) as u32;
                        }
                    }
                    ServerControlMsg::AdminSessionConfirmed { expires_at_ms, operation } => {
                        let _ = event_tx.send(ClientEvent::AdminConfirmed {
                            expires_at_ms,
                            operation,
                        });
                    }
                    ServerControlMsg::ServerUpdateStatus {
                        current_version,
                        latest_version,
                        has_update,
                        installed,
                        message,
                    } => {
                        let _ = event_tx.send(ClientEvent::ServerUpdate {
                            current_version,
                            latest_version,
                            has_update,
                            installed,
                            message,
                        });
                    }
                    ServerControlMsg::StateUpdated {
                        channels,
                        users,
                        groups,
                        server_name,
                        max_clients,
                        screen_share,
                    } => {
                        let _ = event_tx.send(ClientEvent::StateUpdated {
                            channels,
                            users,
                            groups,
                            server_name,
                            max_clients,
                            screen_share,
                        });
                    }
                    ServerControlMsg::StateDelta { users, removed_user_ids, channels, groups } => {
                        state_cache.apply(users, removed_user_ids, channels, groups);
                        let _ = event_tx.send(ClientEvent::StateUpdated {
                            channels: state_cache.channels.clone(),
                            users: state_cache.users.values().cloned().collect(),
                            groups: state_cache.groups.clone(),
                            server_name: None,
                            max_clients: None,
                            screen_share: None,
                        });
                    }
                    ServerControlMsg::ChannelInviteCreated { invite } => {
                        let _ = event_tx.send(ClientEvent::Notice(format!(
                            "Channel invite: {}",
                            invite.code
                        )));
                    }
                    ServerControlMsg::JoinedRoom { room_id, history } => {
                        current_room = room_id;
                        screen_video_capturer = None;
                        screen_audio_capturer = None;
                        latest_video_out.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
                        watching_screen_sender = None;
                        screen_audio_peer = None;
                        // Nie czyścimy peers na sztywno — FrameMixer płynnie wygasi poprzednie gainy,
                        // a pakiety z innego pokoju są i tak filtrowane po header.room_id.
                        let _ = event_tx.send(ClientEvent::JoinedRoom { room_id, history });
                    }
                    ServerControlMsg::ChatBroadcast(chat) => {
                        let _ = event_tx.send(ClientEvent::ChatMessage(chat));
                    }
                    ServerControlMsg::Notice { text } => {
                        let _ = event_tx.send(ClientEvent::Notice(text));
                    }
                    ServerControlMsg::Kicked { reason } => {
                        let msg = format!("Disconnected by server: {reason}");
                        let _ = event_tx.send(ClientEvent::Error(msg.clone()));
                        disconnect_reason = msg;
                        break;
                    }
                    ServerControlMsg::ForcedStatus { muted: forced_muted, deafened: forced_deafened, reason } => {
                        muted = forced_muted;
                        deafened = forced_deafened;
                        if let Some(reason) = reason {
                            let _ = event_tx.send(ClientEvent::Notice(format!("Moderator action: {reason}")));
                        }
                    }
                    ServerControlMsg::Error { message } => {
                        let _ = event_tx.send(ClientEvent::Error(message));
                    }
                }
            }
            dgram_res = conn.read_datagram() => {
                let Ok(bytes) = dgram_res else {
                    disconnect_reason = "Lost connection to server.".to_string();
                    connection_lost = true;
                    break;
                };
                let Ok((header, payload)) = protocol::decode(&bytes) else {
                    continue;
                };
                if header.sender_id == my_user_id || header.room_id != current_room {
                    continue;
                }
                match header.packet_type {
                    PacketType::Voice => {
                        voice_loss.record(header.sender_id, header.seq);
                        match peers.entry(header.sender_id) {
                            Entry::Occupied(mut e) => {
                                let peer = e.get_mut();
                                peer.last_packet = Instant::now();
                                peer.jitter.push(header.seq, payload.to_vec());
                            }
                            Entry::Vacant(e) => {
                                if let Ok(decoder) = OpusDecoder::new() {
                                    let mut jitter = JitterBuffer::new(3, 12);
                                    jitter.push(header.seq, payload.to_vec());
                                    let gain = saved_gains.get(&header.sender_id).copied().unwrap_or(1.0);
                                    e.insert(PeerAudioState {
                                        jitter,
                                        decoder,
                                        gain,
                                        last_packet: Instant::now(),
                                        last_level: 0.0,
                                        last_speaking: false,
                                    });
                                }
                            }
                        }
                    }
                    PacketType::ScreenAudio => {
                        if watching_screen_sender != Some(header.sender_id) {
                            continue;
                        }
                        let need_new = screen_audio_peer
                            .as_ref()
                            .is_none_or(|(id, _)| *id != header.sender_id);
                        if need_new {
                            if let Ok(decoder) = OpusDecoder::new() {
                                let mut jitter = JitterBuffer::new(3, 12);
                                jitter.push(header.seq, payload.to_vec());
                                screen_audio_peer = Some((
                                    header.sender_id,
                                    PeerAudioState {
                                        jitter,
                                        decoder,
                                        gain: screen_audio_gain,
                                        last_packet: Instant::now(),
                                        last_level: 0.0,
                                        last_speaking: false,
                                    },
                                ));
                            }
                        } else if let Some((_, peer)) = screen_audio_peer.as_mut() {
                            peer.last_packet = Instant::now();
                            peer.jitter.push(header.seq, payload.to_vec());
                        }
                    }
                }
            }
            _ = tick.tick() => {
                    ui_tick = ui_tick.wrapping_add(1);
                    if ui_tick % 50 == 0 {
                        ping_nonce = ping_nonce.wrapping_add(1);
                        let sent_at_ms = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis() as u64;
                        let _ = out_ctrl_tx.send(ClientControlMsg::Ping {
                            nonce: ping_nonce,
                            sent_at_ms,
                        });
                        let _ = event_tx.send(ClientEvent::Quality {
                            rtt_ms: quality_rtt_ms,
                            packet_loss_pct: voice_loss.percent(),
                        });
                    }
                let ptt_down = audio.ptt_enabled && is_ptt_key_pressed(audio.ptt_vkey);
                let mute_down = audio.mute_vkey != 0 && is_ptt_key_pressed(audio.mute_vkey);
                let deafen_down = audio.deafen_vkey != 0 && is_ptt_key_pressed(audio.deafen_vkey);
                if mute_down && !prev_mute_down {
                    muted = !muted;
                    if !muted { pre_deafen_muted = false; }
                    let _ = event_tx.send(ClientEvent::AudioStateChanged { muted, deafened });
                }
                if deafen_down && !prev_deafen_down {
                    if !deafened {
                        pre_deafen_muted = muted;
                        deafened = true;
                        muted = true;
                    } else {
                        deafened = false;
                        muted = pre_deafen_muted;
                    }
                    let _ = event_tx.send(ClientEvent::AudioStateChanged { muted, deafened });
                }
                prev_mute_down = mute_down;
                prev_deafen_down = deafen_down;
                let mut transmitted_this_tick = false;

                while mic_rx.slots() >= FRAME_SAMPLES {
                    for s in &mut pcm_in {
                        *s = mic_rx.pop().unwrap_or(0.0).clamp(-1.0, 1.0);
                    }
                    if muted || deafened {
                        latest_mic_level = 0.0;
                        tx_hold_frames = 0;
                        continue;
                    }

                    if audio.noise_suppression {
                        ns.process_frame(&mut pcm_in);
                    }

                    if audio.auto_leveling {
                        auto_leveler.process_frame(&mut pcm_in, audio.vad_threshold);
                    }

                    let effective_gain = if audio.mic_gain > 1.0 {
                        // Krzywa kwadratowa: 150% -> 2.25x (+7 dB), 200% -> 4.0x (+12 dB)
                        audio.mic_gain * audio.mic_gain
                    } else {
                        audio.mic_gain
                    };
                    for s in &mut pcm_in {
                        // Miekki limiter tanh() chroni przed przesterem przy duzym booscie
                        *s = (*s * effective_gain).tanh();
                    }

                    let vad_mic_level = rms_level(&pcm_in);
                    if mic_test_enabled {
                        if !deafened && loopback_queue.len() < SAMPLE_RATE as usize {
                            loopback_queue.extend(pcm_in.iter().copied());
                        }
                        continue;
                    }

                    if audio.speech_guard_strength > 0.01 {
                        speech_guard.process_frame(&mut pcm_in);
                    }

                    latest_mic_level = vad_mic_level;

                    if audio.ptt_enabled {
                        if ptt_down {
                            tx_hold_frames = PTT_HOLD_FRAMES;
                        }
                    } else if audio.vad_threshold <= 0.0001 || latest_mic_level >= audio.vad_threshold {
                        tx_hold_frames = VAD_HOLD_FRAMES;
                    }

                    if let Some(st) = sb_stream.as_mut() {
                        let added = st.fill_queues(&mut sb_tx_queue, &mut sb_mon_queue, sb_monitor, FRAME_SAMPLES * 4);
                        if added == 0 && sb_tx_queue.is_empty() {
                            sb_stream = None;
                        }
                    }

                    let mut sb_has_tx = false;
                    for s in &mut pcm_in {
                        if let Some(sb_s) = sb_tx_queue.pop_front() {
                            *s = (*s + sb_s).tanh();
                            sb_has_tx = true;
                        }
                    }
                    if sb_has_tx {
                        tx_hold_frames = tx_hold_frames.max(2);
                    }

                    if tx_hold_frames > 0 {
                        tx_hold_frames -= 1;
                        transmitted_this_tick = true;
                        if let Ok(len) = encoder.encode(&pcm_in, &mut opus_buf) {
                            seq = seq.wrapping_add(1);
                            timestamp = timestamp.wrapping_add(FRAME_SAMPLES as u32);
                            let hdr = PacketHeader::voice(current_room, my_user_id, seq, timestamp);
                            if let Ok(total) = protocol::encode(&hdr, &opus_buf[..len], &mut wire_buf) {
                                let _ = conn.send_datagram(Bytes::copy_from_slice(&wire_buf[..total]));
                            }
                        }
                    }
                }

                if let Some(cap) = screen_audio_capturer.as_mut() {
                    while cap.rx.slots() >= FRAME_SAMPLES {
                        let mut peak = 0.0f32;
                        for s in &mut screen_audio_pcm {
                            let v = cap.rx.pop().unwrap_or(0.0).clamp(-1.0, 1.0);
                            *s = v;
                            let a = v.abs();
                            if a > peak {
                                peak = a;
                            }
                        }
                        if peak > 1e-5 {
                            screen_audio_silent_streak = 0;
                        } else {
                            screen_audio_silent_streak =
                                screen_audio_silent_streak.saturating_add(1);
                        }
                        if screen_audio_silent_streak <= 5 {
                            if let Ok(len) = screen_audio_encoder.encode(&screen_audio_pcm, &mut opus_buf) {
                                screen_audio_seq = screen_audio_seq.wrapping_add(1);
                                screen_audio_ts =
                                    screen_audio_ts.wrapping_add(FRAME_SAMPLES as u32);
                                let hdr = PacketHeader::screen_audio(
                                    current_room,
                                    my_user_id,
                                    screen_audio_seq,
                                    screen_audio_ts,
                                );
                                if let Ok(total) =
                                    protocol::encode(&hdr, &opus_buf[..len], &mut wire_buf)
                                {
                                    let _ = conn.send_datagram(Bytes::copy_from_slice(&wire_buf[..total]));
                                }
                            }
                        }
                    }
                }

                let now = Instant::now();
                peers.retain(|_, p| now.duration_since(p.last_packet) < PEER_TIMEOUT);
                if screen_audio_peer
                    .as_ref()
                    .is_some_and(|(_, p)| now.duration_since(p.last_packet) > Duration::from_millis(500))
                {
                    screen_audio_peer = None;
                }

                let mut decoded_frames: Vec<(u64, [f32; FRAME_SAMPLES], f32)> = Vec::new();
                for (&sender_id, peer) in peers.iter_mut() {
                    if deafened {
                        let _ = peer.jitter.pop();
                        peer.last_level = 0.0;
                        peer.last_speaking = false;
                        continue;
                    }
                    let mut frame = [0.0f32; FRAME_SAMPLES];
                    let res = match peer.jitter.pop() {
                        JitterPop::Packet(pkt) => Some(peer.decoder.decode(&pkt, &mut frame, false)),
                        JitterPop::MissingWithNext(pkt) => Some(peer.decoder.decode(&pkt, &mut frame, true)),
                        JitterPop::Missing => Some(peer.decoder.decode_plc(&mut frame)),
                        JitterPop::Buffering => None,
                    };
                    if let Some(Ok(n)) = res {
                        if n < FRAME_SAMPLES {
                            frame[n..].fill(0.0);
                        }
                        let lvl = rms_level(&frame);
                        peer.last_level = lvl;
                        peer.last_speaking = lvl > PEER_SPEAKING_THRESHOLD;
                        decoded_frames.push((sender_id as u64, frame, peer.gain));
                    } else {
                        peer.last_level *= 0.8;
                        peer.last_speaking = peer.last_level > PEER_SPEAKING_THRESHOLD;
                    }
                }

                let mut screen_audio_frame: Option<([f32; FRAME_SAMPLES], f32)> = None;
                if let Some((sa_sender_id, sa_peer)) = screen_audio_peer.as_mut() {
                    if watching_screen_sender != Some(*sa_sender_id) {
                        let _ = sa_peer.jitter.pop();
                    } else {
                        let mut frame = [0.0f32; FRAME_SAMPLES];
                        let res = match sa_peer.jitter.pop() {
                            JitterPop::Packet(pkt) => {
                                Some(sa_peer.decoder.decode(&pkt, &mut frame, false))
                            }
                            JitterPop::MissingWithNext(pkt) => {
                                Some(sa_peer.decoder.decode(&pkt, &mut frame, true))
                            }
                            JitterPop::Missing => Some(sa_peer.decoder.decode_plc(&mut frame)),
                            JitterPop::Buffering => None,
                        };
                        if let Some(Ok(n)) = res {
                            if n < FRAME_SAMPLES {
                                frame[n..].fill(0.0);
                            }
                            screen_audio_frame = Some((frame, sa_peer.gain));
                        }
                    }
                }

                let master_target = if deafened { 0.0 } else { audio.master_gain };
                let refs: Vec<(u64, &[f32; FRAME_SAMPLES], f32)> = if deafened {
                    Vec::new()
                } else {
                    decoded_frames
                        .iter()
                        .map(|(id, f, g)| (*id, f, *g))
                        .collect()
                };
                mixer.mix_frame(&mut mixed, &refs, master_target);

                let sfx_target = if audio.sfx_enabled { audio.sfx_volume } else { 0.0 };
                let sfx_step = (sfx_target - sfx_gain_current) / FRAME_SAMPLES.max(1) as f32;
                let stream_audio_gain = screen_audio_frame
                    .as_ref()
                    .map(|(_, g)| *g * audio.master_gain)
                    .unwrap_or(0.0);

                for (idx, s) in mixed.iter_mut().enumerate() {
                    sfx_gain_current += sfx_step;
                    let sfx_s = sfx_queue.pop_front().unwrap_or(0.0);
                    let lb_s = if !deafened && mic_test_enabled {
                        loopback_queue.pop_front().unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let mon_s = if sb_monitor && !deafened { sb_mon_queue.pop_front().unwrap_or(0.0) } else { let _ = sb_mon_queue.pop_front(); 0.0 };
                    let sa_s = screen_audio_frame
                        .as_ref()
                        .map(|(f, _)| f[idx] * stream_audio_gain)
                        .unwrap_or(0.0);
                    *s = (*s + sfx_s * sfx_gain_current + lb_s + mon_s + sa_s).tanh();
                }

                for &sample in &mixed {
                    out_resampler.push(sample, |s| {
                        let _ = spk_tx.push(s);
                    });
                }

                let peer_levels = peers
                    .iter()
                    .map(|(&sender_id, p)| PeerAudioLevel {
                        sender_id,
                        speaking: p.last_speaking,
                        level: p.last_level,
                        gain: p.gain,
                    })
                    .collect();
                let _ = event_tx.send(ClientEvent::AudioLevels {
                    mic_level: latest_mic_level,
                    mic_speaking: !muted
                        && !deafened
                        && (transmitted_this_tick || tx_hold_frames > 0),
                    peers: peer_levels,
                });
            }
        }
    }

    drop(out_ctrl_tx);
    drop(screen_video_capturer);
    drop(screen_audio_capturer);
    video_tx_task.abort();
    uni_rx_task.abort();
    reader_task.abort();
    writer_task.abort();
    conn.close(0u32.into(), b"bye");
    let _ = tokio::time::timeout(Duration::from_millis(250), endpoint.wait_idle()).await;

    let _ = event_tx.send(ClientEvent::Disconnected {
        reason: disconnect_reason,
        lost: connection_lost,
    });
    Ok(())
}

struct SoundboardStream {
    rx: std::sync::mpsc::Receiver<f32>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    gain: f32,
    done: bool,
}

impl Drop for SoundboardStream {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl SoundboardStream {
    fn open(path: &str, gain: f32, target_sr: u32) -> Option<Self> {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};

        let path_owned = path.to_string();
        let (tx, rx) = mpsc::sync_channel::<f32>(target_sr as usize);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();

        std::thread::spawn(move || {
            use std::fs::File;
            use symphonia::core::audio::SampleBuffer;
            use symphonia::core::codecs::DecoderOptions;
            use symphonia::core::formats::FormatOptions;
            use symphonia::core::io::MediaSourceStream;
            use symphonia::core::meta::MetadataOptions;
            use symphonia::core::probe::Hint;

            let Ok(file) = File::open(&path_owned) else {
                return;
            };
            let mss = MediaSourceStream::new(Box::new(file), Default::default());
            let mut hint = Hint::new();
            if let Some(ext) = std::path::Path::new(&path_owned)
                .extension()
                .and_then(|e| e.to_str())
            {
                hint.with_extension(ext);
            }

            let Ok(probed) = symphonia::default::get_probe().format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            ) else {
                return;
            };
            let mut format = probed.format;
            let Some(track) = format.default_track() else {
                return;
            };
            let track_id = track.id;
            let src_sr = track.codec_params.sample_rate.unwrap_or(target_sr);
            let Ok(mut decoder) = symphonia::default::get_codecs()
                .make(&track.codec_params, &DecoderOptions::default())
            else {
                return;
            };

            let mut sample_buf: Option<SampleBuffer<f32>> = None;
            let ratio = if src_sr > 0 {
                src_sr as f64 / target_sr as f64
            } else {
                1.0
            };
            let mut frac_pos = 0.0f64;
            let mut prev_s = 0.0f32;
            let mut has_prev = false;

            while !stop_thread.load(Ordering::Relaxed) {
                let packet = match format.next_packet() {
                    Ok(p) => p,
                    Err(_) => break,
                };
                if packet.track_id() != track_id {
                    continue;
                }
                let decoded = match decoder.decode(&packet) {
                    Ok(d) => d,
                    Err(_) => continue,
                };
                let spec = *decoded.spec();
                let ch = spec.channels.count().max(1);
                let buf = sample_buf.get_or_insert_with(|| {
                    SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)
                });
                if buf.capacity() < decoded.frames() * ch {
                    *buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                }
                buf.copy_interleaved_ref(decoded);

                let frames = buf.samples().chunks(ch);
                for frame in frames {
                    if stop_thread.load(Ordering::Relaxed) {
                        return;
                    }
                    let sum: f32 = frame.iter().copied().sum();
                    let s = sum / ch as f32;

                    if src_sr == target_sr || src_sr == 0 {
                        if tx.send(s).is_err() {
                            return;
                        }
                    } else {
                        if !has_prev {
                            prev_s = s;
                            has_prev = true;
                            continue;
                        }
                        while frac_pos < 1.0 {
                            let out = prev_s + (s - prev_s) * frac_pos as f32;
                            if tx.send(out).is_err() {
                                return;
                            }
                            frac_pos += ratio;
                        }
                        frac_pos -= 1.0;
                        prev_s = s;
                    }
                }
            }
        });

        Some(Self {
            rx,
            stop,
            gain: gain.clamp(0.0, 2.0),
            done: false,
        })
    }

    fn fill_queues(
        &mut self,
        tx_q: &mut VecDeque<f32>,
        mon_q: &mut VecDeque<f32>,
        monitor: bool,
        max_add: usize,
    ) -> usize {
        if self.done {
            return 0;
        }
        let mut added = 0;
        while added < max_add {
            match self.rx.try_recv() {
                Ok(raw) => {
                    let s = (raw * self.gain).clamp(-1.0, 1.0);
                    tx_q.push_back(s);
                    if monitor {
                        mon_q.push_back(s);
                    }
                    added += 1;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.done = true;
                    break;
                }
            }
        }
        added
    }
}

#[cfg(test)]
mod auto_leveler_tests {
    use super::AutoLeveler;

    #[test]
    fn agc_boosts_quiet_voice_below_vad_threshold() {
        let mut leveler = AutoLeveler::default();
        let mut frame = vec![0.02_f32; 480];

        leveler.process_frame(&mut frame, 0.014);

        assert!(leveler.gain > 1.0);
        assert!(frame.iter().all(|sample| sample.abs() <= 0.85));
    }

    #[test]
    fn agc_releases_toward_one_on_silence() {
        let mut leveler = AutoLeveler {
            gain: 3.0,
            ..AutoLeveler::default()
        };
        let mut frame = vec![0.001_f32; 480];

        leveler.process_frame(&mut frame, 0.014);

        assert!(leveler.gain < 3.0);
        assert!(leveler.gain >= 1.0);
    }
}
