use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;

use net::e2ee::E2eeSession;
use protocol::p2p::P2pAudioFrame;
use tokio::net::UdpSocket;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use net::e2ee::E2eeKeypair;
use protocol::p2p::{P2pControlMsg, P2pInvite};
use std::time::Duration;

const CTRL_MAGIC: &[u8; 4] = b"STPC";
const INVITE_PREFIX: &str = "ST-P2P-";

fn hex_encode_32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn hex_decode_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn encode_invite_code(invite: &P2pInvite) -> Result<String, serde_json::Error> {
    let json = serde_json::to_vec(invite)?;
    Ok(format!("{}{}", INVITE_PREFIX, URL_SAFE_NO_PAD.encode(json)))
}

pub fn decode_invite_code(code: &str) -> Option<P2pInvite> {
    let body = code.trim().strip_prefix(INVITE_PREFIX)?;
    let raw = URL_SAFE_NO_PAD.decode(body).ok()?;
    serde_json::from_slice(&raw).ok()
}

const MAX_UDP_PACKET: usize = 2048;

struct P2pPeerState {
    nick: String,
    addr: SocketAddr,
    session: E2eeSession,
}

pub struct P2pMesh {
    socket: UdpSocket,
    local_id: u32,
    tx_seq: u64,
    peers: HashMap<u32, P2pPeerState>,
    rx_buf: [u8; MAX_UDP_PACKET],
}

impl P2pMesh {
    pub async fn bind(bind_addr: SocketAddr, local_id: u32) -> io::Result<Self> {
        let socket = UdpSocket::bind(bind_addr).await?;
        Ok(Self {
            socket,
            local_id,
            tx_seq: 0,
            peers: HashMap::new(),
            rx_buf: [0u8; MAX_UDP_PACKET],
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn add_peer(
        &mut self,
        peer_id: u32,
        nick: String,
        addr: SocketAddr,
        session: E2eeSession,
    ) -> String {
        let sas = session.safety_code().to_string();
        self.peers.insert(
            peer_id,
            P2pPeerState {
                nick,
                addr,
                session,
            },
        );
        sas
    }

    pub fn remove_peer(&mut self, peer_id: u32) {
        self.peers.remove(&peer_id);
    }

    pub fn peer_safety_codes(&self) -> Vec<(u32, String, String)> {
        self.peers
            .iter()
            .map(|(&id, p)| (id, p.nick.clone(), p.session.safety_code().to_string()))
            .collect()
    }

    pub async fn send_audio_frame(&mut self, opus_frame: &[u8]) -> usize {
        self.tx_seq = self.tx_seq.wrapping_add(1);
        let seq = self.tx_seq;
        let mut sent = 0usize;

        for peer in self.peers.values() {
            if let Ok(ciphertext) = peer.session.encrypt_frame(self.local_id, seq, opus_frame) {
                let packet = P2pAudioFrame {
                    sender_id: self.local_id,
                    seq,
                    ciphertext,
                }
                .encode();
                if self.socket.send_to(&packet, peer.addr).await.is_ok() {
                    sent += 1;
                }
            }
        }
        sent
    }

    pub async fn recv_audio_frame(&mut self) -> io::Result<Option<(u32, Vec<u8>)>> {
        let (len, _from) = self.socket.recv_from(&mut self.rx_buf).await?;
        let Some(frame) = P2pAudioFrame::decode(&self.rx_buf[..len]) else {
            return Ok(None);
        };
        let Some(peer) = self.peers.get(&frame.sender_id) else {
            return Ok(None);
        };
        match peer
            .session
            .decrypt_frame(frame.sender_id, frame.seq, &frame.ciphertext)
        {
            Ok(plaintext) => Ok(Some((frame.sender_id, plaintext))),
            Err(()) => Ok(None),
        }
    }
    pub async fn accept_one_peer(
        &mut self,
        host_nick: &str,
        expected_password: Option<&str>,
        next_peer_id: u32,
        timeout: Duration,
    ) -> io::Result<Option<(u32, String, String)>> {
        let recv_res = tokio::time::timeout(timeout, self.socket.recv_from(&mut self.rx_buf)).await;
        let Ok(Ok((len, peer_addr))) = recv_res else {
            return Ok(None);
        };
        if len < 4 || &self.rx_buf[..4] != CTRL_MAGIC {
            return Ok(None);
        }
        let Ok(P2pControlMsg::Hello {
            nick,
            x25519_pub_hex,
            password,
            ..
        }) = serde_json::from_slice::<P2pControlMsg>(&self.rx_buf[4..len])
        else {
            return Ok(None);
        };

        if let Some(exp) = expected_password.filter(|p| !p.is_empty()) {
            let got = password.as_deref().unwrap_or("");
            if !net::constant_time_eq(got.as_bytes(), exp.as_bytes()) {
                return Ok(None);
            }
        }
        let Some(peer_pub) = hex_decode_32(&x25519_pub_hex) else {
            return Ok(None);
        };
        let host_kp = E2eeKeypair::generate();
        let host_pub_hex = hex_encode_32(&host_kp.public_bytes());
        let sas = self.add_peer(
            next_peer_id,
            nick.clone(),
            peer_addr,
            host_kp.into_session(peer_pub),
        );

        let welcome = P2pControlMsg::Welcome {
            assigned_id: next_peer_id,
            host_nick: host_nick.to_string(),
            host_x25519_pub_hex: host_pub_hex,
            peers: Vec::new(),
        };
        let mut pkt = CTRL_MAGIC.to_vec();
        pkt.extend_from_slice(&serde_json::to_vec(&welcome).unwrap_or_default());
        self.socket.send_to(&pkt, peer_addr).await?;
        Ok(Some((next_peer_id, nick, sas)))
    }

    pub async fn join_host(
        bind_addr: SocketAddr,
        invite: &P2pInvite,
        nick: &str,
        ed25519_pub_hex: &str,
        password: Option<String>,
        timeout: Duration,
    ) -> io::Result<Option<(Self, String, String)>> {
        let host_addr: SocketAddr = invite
            .host_addr
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad host addr"))?;
        let mut mesh = Self::bind(bind_addr, 0).await?;
        let kp = E2eeKeypair::generate();
        let hello = P2pControlMsg::Hello {
            nick: nick.to_string(),
            ed25519_pub_hex: ed25519_pub_hex.to_string(),
            x25519_pub_hex: hex_encode_32(&kp.public_bytes()),
            signature_hex: String::new(),
            password,
        };
        let mut pkt = CTRL_MAGIC.to_vec();
        pkt.extend_from_slice(&serde_json::to_vec(&hello).unwrap_or_default());
        mesh.socket.send_to(&pkt, host_addr).await?;

        let recv_res = tokio::time::timeout(timeout, mesh.socket.recv_from(&mut mesh.rx_buf)).await;
        let Ok(Ok((len, _))) = recv_res else {
            return Ok(None);
        };
        if len < 4 || &mesh.rx_buf[..4] != CTRL_MAGIC {
            return Ok(None);
        }
        let Ok(P2pControlMsg::Welcome {
            assigned_id,
            host_nick,
            host_x25519_pub_hex,
            ..
        }) = serde_json::from_slice::<P2pControlMsg>(&mesh.rx_buf[4..len])
        else {
            return Ok(None);
        };
        let Some(host_pub) = hex_decode_32(&host_x25519_pub_hex) else {
            return Ok(None);
        };

        mesh.local_id = assigned_id;
        let sas = mesh.add_peer(1, host_nick.clone(), host_addr, kp.into_session(host_pub));
        Ok(Some((mesh, host_nick, sas)))
    }
}

// === Trwala sesja P2P (Direct + Hole Punching + Auto-Fallback na Relay STR1) ===
const PUNCH_MAGIC: &[u8; 4] = b"STPP";
const PUNCH_ACK_MAGIC: &[u8; 4] = b"STPA";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerTransport {
    Punching,
    Direct,
    Relay,
}

#[derive(Debug, Clone)]
pub struct P2pSessionStatus {
    pub room_code: String,
    pub transport: PeerTransport,
    pub peer_addr: Option<SocketAddr>,
    pub sas_code: Option<String>,
    pub peer_nick: Option<String>,
}

pub struct P2pSession {
    socket: UdpSocket,
    relay_addr: SocketAddr,
    room_code: String,
    peer_addr: Option<SocketAddr>,
    transport: PeerTransport,
    punch_started: Option<std::time::Instant>,
    last_ping: std::time::Instant,
    rx_buf: [u8; MAX_UDP_PACKET],
}

impl P2pSession {
    pub async fn bind(relay_addr: SocketAddr, room_code: String) -> io::Result<Self> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        Ok(Self {
            socket,
            relay_addr,
            room_code,
            peer_addr: None,
            transport: PeerTransport::Punching,
            punch_started: None,
            last_ping: std::time::Instant::now(),
            rx_buf: [0u8; MAX_UDP_PACKET],
        })
    }

    pub fn status(&self) -> P2pSessionStatus {
        P2pSessionStatus {
            room_code: self.room_code.clone(),
            transport: self.transport,
            peer_addr: self.peer_addr,
            sas_code: None,
            peer_nick: None,
        }
    }

    pub fn transport(&self) -> PeerTransport {
        self.transport
    }

    pub async fn send_keepalive_if_due(&mut self) {
        if self.last_ping.elapsed() >= Duration::from_secs(20) {
            let pkt = protocol::relay::encode_relay_msg(&protocol::relay::RelayMsg::Ping);
            let _ = self.socket.send_to(&pkt, self.relay_addr).await;
            self.last_ping = std::time::Instant::now();
        }
    }

    pub async fn register_room(&self, room_name: &str, has_password: bool) -> io::Result<()> {
        let pkt = protocol::relay::encode_relay_msg(&protocol::relay::RelayMsg::Register {
            room_code: self.room_code.clone(),
            room_name: room_name.to_string(),
            has_password,
        });
        self.socket.send_to(&pkt, self.relay_addr).await?;
        Ok(())
    }

    pub async fn join_room(&self) -> io::Result<()> {
        let pkt = protocol::relay::encode_relay_msg(&protocol::relay::RelayMsg::Join {
            room_code: self.room_code.clone(),
        });
        self.socket.send_to(&pkt, self.relay_addr).await?;
        Ok(())
    }

    /// Wysyla probe STPP w strone peera i automatycznie przelacza na Relay po 2.5 s bez STPA.
    pub async fn tick_punch(&mut self) {
        let Some(peer_addr) = self.peer_addr else {
            return;
        };
        if self.transport != PeerTransport::Punching {
            return;
        }
        let started = *self
            .punch_started
            .get_or_insert_with(std::time::Instant::now);
        if started.elapsed() >= Duration::from_millis(2500) {
            self.transport = PeerTransport::Relay;
            return;
        }
        let mut pkt = Vec::with_capacity(4 + self.room_code.len());
        pkt.extend_from_slice(PUNCH_MAGIC);
        pkt.extend_from_slice(self.room_code.as_bytes());
        let _ = self.socket.send_to(&pkt, peer_addr).await;
    }

    /// Wysyla zaszyfrowana ramke bezposrednio (Direct) albo owinieta w STR1 Data (Relay/Punching).
    pub async fn send_payload(&self, payload: &[u8]) -> io::Result<()> {
        match (self.transport, self.peer_addr) {
            (PeerTransport::Direct, Some(addr)) => {
                self.socket.send_to(payload, addr).await?;
            }
            _ => {
                let wrapped = protocol::relay::encode_relay_msg(&protocol::relay::RelayMsg::Data {
                    room_code: self.room_code.clone(),
                    payload: payload.to_vec(),
                });
                self.socket.send_to(&wrapped, self.relay_addr).await?;
            }
        }
        Ok(())
    }

    /// Odbiera pojedynczy pakiet, obslugujac STR1 (relay), STPP/STPA (hole punching) i dane E2EE.
    pub async fn recv_event(&mut self) -> io::Result<Option<Vec<u8>>> {
        let (len, from) = self.socket.recv_from(&mut self.rx_buf).await?;
        let data = &self.rx_buf[..len];

        if data.starts_with(PUNCH_MAGIC) {
            if from != self.relay_addr {
                self.peer_addr = Some(from);
                self.transport = PeerTransport::Direct;
                let mut ack = Vec::with_capacity(4 + self.room_code.len());
                ack.extend_from_slice(PUNCH_ACK_MAGIC);
                ack.extend_from_slice(self.room_code.as_bytes());
                let _ = self.socket.send_to(&ack, from).await;
            }
            return Ok(None);
        }

        if data.starts_with(PUNCH_ACK_MAGIC) {
            if from != self.relay_addr {
                self.peer_addr = Some(from);
                self.transport = PeerTransport::Direct;
            }
            return Ok(None);
        }

        if data.starts_with(protocol::relay::RELAY_MAGIC) {
            if let Some(msg) = protocol::relay::decode_relay_msg(data) {
                match msg {
                    protocol::relay::RelayMsg::PeerCandidate { peer_addr, .. } => {
                        self.peer_addr = Some(peer_addr);
                        self.transport = PeerTransport::Punching;
                        self.punch_started = Some(std::time::Instant::now());
                    }
                    protocol::relay::RelayMsg::Data { payload, .. } => {
                        return Ok(Some(payload));
                    }
                    _ => {}
                }
            }
            return Ok(None);
        }

        Ok(Some(data.to_vec()))
    }
}

#[derive(Debug, Clone)]
pub enum P2pCmd {
    Stop,
    UpdateAudio(crate::AudioSettings),
}

#[derive(Clone)]
pub struct P2pSessionHandle {
    pub cmd_tx: tokio::sync::mpsc::UnboundedSender<P2pCmd>,
    pub status: std::sync::Arc<std::sync::Mutex<P2pSessionStatus>>,
    completion: tokio::sync::watch::Receiver<bool>,
}

impl P2pSessionHandle {
    pub fn completion(&self) -> tokio::sync::watch::Receiver<bool> {
        self.completion.clone()
    }

    pub fn is_finished(&self) -> bool {
        *self.completion.borrow()
    }

    pub fn update_audio(&self, settings: crate::AudioSettings) {
        let _ = self.cmd_tx.send(P2pCmd::UpdateAudio(settings));
    }
    pub fn snapshot(&self) -> P2pSessionStatus {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| P2pSessionStatus {
                room_code: String::new(),
                transport: PeerTransport::Punching,
                peer_addr: None,
                sas_code: None,
                peer_nick: None,
            })
    }

    pub fn stop(&self) {
        let _ = self.cmd_tx.send(P2pCmd::Stop);
    }
}

pub fn spawn_p2p_session(
    mut session: P2pSession,
    is_host: bool,
    room_name: String,
    has_password: bool,
    local_nick: String,
) -> P2pSessionHandle {
    use cpal::traits::StreamTrait;
    use dsp_audio::{OpusDecoder, OpusEncoder};
    use net::e2ee::{E2eeKeypair, E2eeSession};

    const KEY_MAGIC: &[u8; 4] = b"STEK";
    const ENC_MAGIC: &[u8; 4] = b"STAE";
    const NICK_MAGIC: &[u8; 4] = b"STNK";

    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<P2pCmd>();
    let (completion_tx, completion) = tokio::sync::watch::channel(false);
    let status = std::sync::Arc::new(std::sync::Mutex::new(session.status()));
    let status_bg = status.clone();

    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            eprintln!("[P2P] Failed to start runtime");
            let _ = completion_tx.send(true);
            return;
        };

        rt.block_on(async move {
            if is_host {
                let _ = session.register_room(&room_name, has_password).await;
            } else {
                let _ = session.join_room().await;
            }

            let local_sender_id: u32 = if is_host { 1 } else { 2 };
            let peer_sender_id: u32 = if is_host { 2 } else { 1 };

            let mut local_kp = Some(E2eeKeypair::generate());
            let local_pub = local_kp.as_ref().unwrap().public_bytes();
            let mut key_pkt = [0u8; 36];
            key_pkt[..4].copy_from_slice(KEY_MAGIC);
            key_pkt[4..36].copy_from_slice(&local_pub);

            let mut e2ee: Option<E2eeSession> = None;
            let mut local_sas: Option<String> = None;
            let mut peer_nick: Option<String> = None;
            let clean_nick = local_nick.trim();
            let nick_bytes = clean_nick.as_bytes();
            let nick_len = nick_bytes.len().min(32);
            let mut nick_pkt = Vec::with_capacity(4 + nick_len);
            nick_pkt.extend_from_slice(NICK_MAGIC);
            nick_pkt.extend_from_slice(&nick_bytes[..nick_len]);
            let mut seq: u32 = 0;

            let in_audio = crate::open_input_stream(None).ok();
            let out_audio = crate::open_output_stream(None).ok();

            let (in_stream, mut mic_rx) = match in_audio {
                Some((s, rx, _, _)) => {
                    let _ = s.play();
                    (Some(s), Some(rx))
                }
                None => (None, None),
            };
            let (out_stream, mut spk_tx, mut out_resampler) = match out_audio {
                Some((s, tx, rs, _, _)) => {
                    let _ = s.play();
                    (Some(s), Some(tx), Some(rs))
                }
                None => (None, None, None),
            };

            let mut encoder = OpusEncoder::new(crate::DEFAULT_BITRATE_BPS).ok();
            let mut decoder = OpusDecoder::new().ok();
            let mut pcm_in = [0.0f32; 960];
            let mut pcm_out = [0.0f32; 960];
            let mut opus_buf = [0u8; MAX_UDP_PACKET];
            let mut p2p_audio_cfg = crate::AudioSettings::default();
            let mut tx_hold_frames: u8 = 0;

            let mut audio_tick = tokio::time::interval(Duration::from_millis(20));
            let mut punch_tick = tokio::time::interval(Duration::from_millis(250));

            loop {
                tokio::select! {
                    _ = audio_tick.tick() => {
                        if let (Some(rx), Some(enc)) = (mic_rx.as_mut(), encoder.as_mut()) {
                            if rx.slots() >= 960 {
                                let mut sum_sq = 0.0f32;
                                for s in pcm_in.iter_mut() {
                                    let v = rx.pop().unwrap_or(0.0);
                                    *s = v;
                                    sum_sq += v * v;
                                }
                                let rms = (sum_sq / pcm_in.len() as f32).sqrt();
                                let ptt_down = p2p_audio_cfg.ptt_enabled && crate::is_ptt_key_pressed(p2p_audio_cfg.ptt_vkey);

                                if p2p_audio_cfg.ptt_enabled {
                                    if ptt_down {
                                        tx_hold_frames = crate::PTT_HOLD_FRAMES;
                                    }
                                } else if p2p_audio_cfg.vad_threshold <= 0.0001 || rms >= p2p_audio_cfg.vad_threshold {
                                    tx_hold_frames = crate::VAD_HOLD_FRAMES;
                                }

                                if tx_hold_frames > 0 {
                                    tx_hold_frames -= 1;
                                    if let Ok(len) = enc.encode(&pcm_in, &mut opus_buf) {
                                        if let Some(sec) = e2ee.as_ref() {
                                            seq = seq.wrapping_add(1);
                                            if let Ok(ct) = sec.encrypt_frame(local_sender_id, seq as u64, &opus_buf[..len]) {
                                                let mut pkt = Vec::with_capacity(8 + ct.len());
                                                pkt.extend_from_slice(ENC_MAGIC);
                                                pkt.extend_from_slice(&seq.to_le_bytes());
                                                pkt.extend_from_slice(&ct);
                                                let _ = session.send_payload(&pkt).await;
                                            }
                                        } else {
                                            let _ = session.send_payload(&opus_buf[..len]).await;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ = punch_tick.tick() => {
                        session.tick_punch().await;
                        session.send_keepalive_if_due().await;
                        if e2ee.is_none() {
                            if let Err(e) = session.send_payload(&key_pkt).await {
                                eprintln!("[P2P] TX STEK err: {e}");
                            }
                        }
                        if peer_nick.is_none() && nick_pkt.len() > 4 {
                            if let Err(e) = session.send_payload(&nick_pkt).await {
                                eprintln!("[P2P] TX STNK err: {e}");
                            }
                        }
                        if let Ok(mut g) = status_bg.lock() {
                            let mut st = session.status();
                            st.sas_code = local_sas.clone();
                            st.peer_nick = peer_nick.clone();
                            *g = st;
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        match cmd {
                            Some(P2pCmd::Stop) | None => break,
                            Some(P2pCmd::UpdateAudio(cfg)) => {
                                p2p_audio_cfg = cfg;
                            }
                        }
                    }
                    res = session.recv_event() => {
                        if let Ok(Some(payload)) = res {
                            if payload.len() > 4 && &payload[..4] == NICK_MAGIC {
                                if let Ok(s) = std::str::from_utf8(&payload[4..]) {
                                    let trimmed = s.trim();
                                    if !trimmed.is_empty() {
                                        let is_new = peer_nick.is_none();
                                        peer_nick = Some(trimmed.chars().take(32).collect());
                                        if is_new {
                                            eprintln!("[P2P] RX STNK: {trimmed}");
                                            let _ = session.send_payload(&key_pkt).await;
                                            if nick_pkt.len() > 4 { let _ = session.send_payload(&nick_pkt).await; }
                                        }
                                    }
                                }
                            } else if payload.len() == 36 && &payload[..4] == KEY_MAGIC {
                                let mut peer_pub = [0u8; 32];
                                peer_pub.copy_from_slice(&payload[4..36]);
                                if e2ee.is_none() {
                                    if let Some(kp) = local_kp.take() {
                                        let sec = kp.into_session(peer_pub);
                                        let sc = sec.safety_code().to_string();
                                        eprintln!("[P2P] RX STEK -> SAS={sc}");
                                        local_sas = Some(sc);
                                        e2ee = Some(sec);
                                    }
                                }
                                let _ = session.send_payload(&key_pkt).await;
                                if nick_pkt.len() > 4 { let _ = session.send_payload(&nick_pkt).await; }
                            } else if payload.len() > 8 && &payload[..4] == ENC_MAGIC {
                                let rx_seq = u32::from_le_bytes([
                                    payload[4], payload[5], payload[6], payload[7]
                                ]);
                                if let (Some(sec), Some(dec), Some(tx), Some(rs)) =
                                    (e2ee.as_ref(), decoder.as_mut(), spk_tx.as_mut(), out_resampler.as_mut())
                                {
                                    if let Ok(pt) = sec.decrypt_frame(peer_sender_id, rx_seq as u64, &payload[8..]) {
                                        if let Ok(n) = dec.decode(&pt, &mut pcm_out, false) {
                                            const P2P_RX_GAIN: f32 = 2.0;
                                            for &sample in &pcm_out[..n] {
                                                let boosted = (sample * P2P_RX_GAIN).tanh();
                                                rs.push(boosted, |out_s| {
                                                    let _ = tx.push(out_s);
                                                });
                                            }
                                        }
                                    }
                                }
                            } else if let (Some(dec), Some(tx), Some(rs)) =
                                (decoder.as_mut(), spk_tx.as_mut(), out_resampler.as_mut())
                            {
                                if let Ok(n) = dec.decode(&payload, &mut pcm_out, false) {
                                    const P2P_RX_GAIN: f32 = 2.0;
                                    for &sample in &pcm_out[..n] {
                                        let boosted = (sample * P2P_RX_GAIN).tanh();
                                        rs.push(boosted, |out_s| {
                                            let _ = tx.push(out_s);
                                        });
                                    }
                                }
                            }
                        }
                        if let Ok(mut g) = status_bg.lock() {
                            let mut st = session.status();
                            st.sas_code = local_sas.clone();
                            st.peer_nick = peer_nick.clone();
                            *g = st;
                        }
                    }
                }
            }

            drop(in_stream);
            drop(out_stream);
        });
        drop(rt);
        let _ = completion_tx.send(true);
    });

    P2pSessionHandle {
        cmd_tx,
        status,
        completion,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use net::e2ee::E2eeKeypair;

    #[tokio::test]
    async fn p2p_mesh_two_peers_e2ee_audio_roundtrip() {
        let mut alice = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 1)
            .await
            .unwrap();
        let mut bob = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 2)
            .await
            .unwrap();
        let a_addr = alice.local_addr().unwrap();
        let b_addr = bob.local_addr().unwrap();

        let a_kp = E2eeKeypair::generate();
        let b_kp = E2eeKeypair::generate();
        let (a_pub, b_pub) = (a_kp.public_bytes(), b_kp.public_bytes());

        let sas_a = alice.add_peer(2, "Bob".into(), b_addr, a_kp.into_session(b_pub));
        let sas_b = bob.add_peer(1, "Alice".into(), a_addr, b_kp.into_session(a_pub));
        assert_eq!(sas_a, sas_b);

        let sent = alice.send_audio_frame(b"opus-frame-from-alice").await;
        assert_eq!(sent, 1);
        let (sender, pt) = bob.recv_audio_frame().await.unwrap().expect("bob recv");
        assert_eq!(sender, 1);
        assert_eq!(pt, b"opus-frame-from-alice");

        let sent_back = bob.send_audio_frame(b"opus-frame-from-bob").await;
        assert_eq!(sent_back, 1);
        let (sender2, pt2) = alice.recv_audio_frame().await.unwrap().expect("alice recv");
        assert_eq!(sender2, 2);
        assert_eq!(pt2, b"opus-frame-from-bob");
    }

    #[tokio::test]
    async fn p2p_mesh_drops_corrupted_or_unknown_packet() {
        let mut bob = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 2)
            .await
            .unwrap();
        let b_addr = bob.local_addr().unwrap();
        let attacker = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        attacker
            .send_to(&[0xDE, 0xAD, 0xBE, 0xEF], b_addr)
            .await
            .unwrap();
        assert!(bob.recv_audio_frame().await.unwrap().is_none());
    }
    #[tokio::test]
    async fn p2p_invite_and_handshake_e2ee_roundtrip() {
        let mut host = P2pMesh::bind("127.0.0.1:0".parse().unwrap(), 1)
            .await
            .unwrap();
        let invite = P2pInvite {
            host_addr: host.local_addr().unwrap().to_string(),
            host_pub_hex: "host_ed25519".into(),
            room_name: "Squad".into(),
            has_password: true,
        };
        let code = encode_invite_code(&invite).unwrap();
        let decoded = decode_invite_code(&code).expect("decode invite");
        assert_eq!(decoded, invite);

        let host_task = tokio::spawn(async move {
            let res = host
                .accept_one_peer("Host", Some("secret123"), 2, Duration::from_secs(2))
                .await
                .unwrap();
            (host, res)
        });

        let (mut guest, host_nick, guest_sas) = P2pMesh::join_host(
            "127.0.0.1:0".parse().unwrap(),
            &decoded,
            "Guest",
            "guest_ed25519",
            Some("secret123".into()),
            Duration::from_secs(2),
        )
        .await
        .unwrap()
        .expect("guest joined");

        let (mut host, host_res) = host_task.await.unwrap();
        let (peer_id, peer_nick, host_sas) = host_res.expect("host accepted");
        assert_eq!(peer_id, 2);
        assert_eq!(peer_nick, "Guest");
        assert_eq!(host_nick, "Host");
        assert_eq!(host_sas, guest_sas);

        guest.send_audio_frame(b"hello-p2p-e2ee").await;
        let (sender, pt) = host.recv_audio_frame().await.unwrap().expect("host recv");
        assert_eq!(sender, 2);
        assert_eq!(pt, b"hello-p2p-e2ee");
    }
}
