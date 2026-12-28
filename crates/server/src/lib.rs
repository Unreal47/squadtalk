use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod i18n;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use bytes::Bytes;
use protocol::{
    ChannelInfo, ChatMessage, ChatScope, ClientControlMsg, PacketType, ServerControlMsg, UserInfo,
    MAX_CHANNEL_DESC_LEN, MAX_CHANNEL_NAME_LEN, MAX_CHAT_TEXT_LEN, MAX_IMAGE_DIMENSION,
    MAX_IMAGE_PIXELS, MAX_IMAGE_RAW_BYTES, MAX_KICK_REASON_LEN, MAX_NICK_LEN, MAX_UDP_PACKET,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Notify};

const DEFAULT_ROOM_ID: u16 = 1;
const MAX_HISTORY: usize = 50;
const MAX_LOGS: usize = 200;
const MAX_CHANNELS: usize = 64;
const MAX_TOTAL_CONNS: usize = 200;
const MAX_CONNS_PER_IP: usize = 5;
const CLIENT_OUTBOUND_QUEUE: usize = 64;
const MAX_AUTH_FAILS_PER_MIN: u32 = 5;

const CHANNELS_FILE: &str = "channels.json";
const ADMINS_FILE: &str = "admins.json";
const BANS_FILE: &str = "bans.json";
const ADMIN_TOKEN_FILE: &str = "admin_token.txt";
const SERVER_INFO_FILE: &str = "server_info.json";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ServerMetaFile {
    #[serde(default = "default_server_name")]
    name: String,
    #[serde(default)]
    info: String,
    #[serde(default = "default_max_clients")]
    max_clients: u32,
    #[serde(default)]
    password: String,
}

fn default_server_name() -> String {
    "SquadTalk Server".to_string()
}

fn default_max_clients() -> u32 {
    32
}

fn load_or_create_server_meta(path: &std::path::Path) -> ServerMetaFile {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(mut parsed) = serde_json::from_str::<ServerMetaFile>(&raw) {
            parsed.name = parsed.name.trim().chars().take(64).collect();
            if parsed.name.is_empty() {
                parsed.name = default_server_name();
            }
            parsed.info = parsed.info.trim().chars().take(512).collect();
            return parsed;
        }
    }
    let meta = ServerMetaFile {
        name: default_server_name(),
        info: String::new(),
        max_clients: default_max_clients(),
        password: String::new(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&meta) {
        let _ = std::fs::write(path, json);
    }
    meta
}
const CERT_FILE: &str = "server_cert.der";
const KEY_FILE: &str = "server_key.der";

#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub bind_addr: SocketAddr,
    pub data_dir: PathBuf,
    pub admin_token_override: Option<String>,
    pub print_stdout: bool,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            bind_addr: "0.0.0.0:9987".parse().unwrap(),
            data_dir: PathBuf::from("."),
            admin_token_override: None,
            print_stdout: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerLogEntry {
    pub seq: u64,
    pub time_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedClientSummary {
    pub user_id: u32,
    pub identity_id: String,
    pub remote_ip: String,
    pub nick: String,
    pub room_id: u16,
    pub muted: bool,
    pub deafened: bool,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSnapshot {
    pub running: bool,
    pub bind_addr: String,
    pub fingerprint: String,
    pub admin_token: String,
    pub channels: Vec<ChannelInfo>,
    pub users: Vec<ConnectedClientSummary>,
    pub banned_ips: Vec<String>,
    pub banned_identities: Vec<String>,
    pub logs: Vec<ServerLogEntry>,
}

#[derive(Clone)]
pub struct ServerHandle {
    local_addr: SocketAddr,
    fingerprint: String,
    admin_token: String,
    endpoint: quinn::Endpoint,
    state: Arc<Mutex<ServerState>>,
    shutdown: Arc<Notify>,
    runtime: tokio::runtime::Handle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedChannel {
    id: u16,
    name: String,
    desc: String,
    password_hash: Option<String>,
    is_default: bool,
    max_users: u16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct BanList {
    ips: HashSet<IpAddr>,
    identities: HashSet<String>,
}

struct ChannelRecord {
    meta: PersistedChannel,
    history: VecDeque<ChatMessage>,
}

impl ChannelRecord {
    fn to_info(&self) -> ChannelInfo {
        ChannelInfo {
            id: self.meta.id,
            name: self.meta.name.clone(),
            desc: self.meta.desc.clone(),
            has_password: self.meta.password_hash.is_some(),
            is_default: self.meta.is_default,
            max_users: self.meta.max_users,
        }
    }
}

struct ClientHandle {
    user_id: u32,
    identity_id: String,
    remote_ip: IpAddr,
    nick: String,
    room_id: u16,
    muted: bool,
    deafened: bool,
    is_admin: bool,
    conn: quinn::Connection,
    ctrl_tx: mpsc::Sender<ServerControlMsg>,
}

impl ClientHandle {
    fn to_info(&self) -> UserInfo {
        UserInfo {
            user_id: self.user_id,
            identity_id: self.identity_id.clone(),
            nick: self.nick.clone(),
            room_id: self.room_id,
            muted: self.muted,
            deafened: self.deafened,
            is_admin: self.is_admin,
        }
    }

    fn to_summary(&self) -> ConnectedClientSummary {
        ConnectedClientSummary {
            user_id: self.user_id,
            identity_id: self.identity_id.clone(),
            remote_ip: self.remote_ip.to_string(),
            nick: self.nick.clone(),
            room_id: self.room_id,
            muted: self.muted,
            deafened: self.deafened,
            is_admin: self.is_admin,
        }
    }

    fn send_or_drop(&self, msg: ServerControlMsg) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.ctrl_tx.try_send(msg) {
            eprintln!(
                "[DOS] Disconnected slow client #{} ({}) — outbound queue full.",
                self.user_id, self.remote_ip
            );
            self.conn.close(4u32.into(), b"slow consumer");
        }
    }
}

struct RateWindow {
    max_events: u32,
    window: Duration,
    count: u32,
    start: Instant,
}

impl RateWindow {
    fn new(max_events: u32, window: Duration) -> Self {
        Self {
            max_events,
            window,
            count: 0,
            start: Instant::now(),
        }
    }

    fn check(&mut self) -> u32 {
        let now = Instant::now();
        if now.duration_since(self.start) >= self.window {
            self.start = now;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        self.count
    }

    fn allow(&mut self) -> bool {
        self.check() <= self.max_events
    }
}

struct ServerState {
    running: bool,
    print_stdout: bool,
    tr: Arc<i18n::Translator>,
    next_user_id: u32,
    next_msg_id: u64,
    next_log_seq: u64,
    server_name: String,
    server_info: String,
    max_clients: u32,
    server_password: String,
    admin_token: String,
    admin_identities: HashSet<String>,
    bans: BanList,
    total_conns: usize,
    ip_conns: HashMap<IpAddr, usize>,
    auth_failures: HashMap<IpAddr, (u32, Instant)>,
    channels: BTreeMap<u16, ChannelRecord>,
    clients: HashMap<u32, ClientHandle>,
    server_history: VecDeque<ChatMessage>,
    logs: VecDeque<ServerLogEntry>,
    channels_path: PathBuf,
    admins_path: PathBuf,
    bans_path: PathBuf,
}

fn lock_state(m: &Mutex<ServerState>) -> MutexGuard<'_, ServerState> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct ConnGuard {
    state: Arc<Mutex<ServerState>>,
    ip: IpAddr,
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let mut st = lock_state(&self.state);
        st.total_conns = st.total_conns.saturating_sub(1);
        if let Some(cnt) = st.ip_conns.get_mut(&self.ip) {
            *cnt = cnt.saturating_sub(1);
            if *cnt == 0 {
                st.ip_conns.remove(&self.ip);
            }
        }
    }
}

impl ServerState {
    fn log(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.print_stdout {
            println!("{text}");
        }
        self.next_log_seq = self.next_log_seq.saturating_add(1);
        self.logs.push_back(ServerLogEntry {
            seq: self.next_log_seq,
            time_ms: now_ms(),
            text,
        });
        while self.logs.len() > MAX_LOGS {
            self.logs.pop_front();
        }
    }

    fn is_admin(&self, user_id: u32) -> bool {
        self.clients
            .get(&user_id)
            .map(|c| c.is_admin)
            .unwrap_or(false)
    }

    fn is_auth_locked(&mut self, ip: IpAddr) -> bool {
        let now = Instant::now();
        if let Some((count, since)) = self.auth_failures.get(&ip) {
            if now.duration_since(*since) >= Duration::from_secs(60) {
                self.auth_failures.remove(&ip);
                return false;
            }
            return *count >= MAX_AUTH_FAILS_PER_MIN;
        }
        false
    }

    fn record_auth_failure(&mut self, ip: IpAddr) {
        let now = Instant::now();
        let entry = self.auth_failures.entry(ip).or_insert((0, now));
        if now.duration_since(entry.1) >= Duration::from_secs(60) {
            *entry = (1, now);
        } else {
            entry.0 = entry.0.saturating_add(1);
        }
    }

    fn snapshot_lists(&self) -> (Vec<ChannelInfo>, Vec<UserInfo>) {
        let channels = self.channels.values().map(ChannelRecord::to_info).collect();
        let mut users: Vec<UserInfo> = self.clients.values().map(ClientHandle::to_info).collect();
        users.sort_by_key(|u| u.user_id);
        (channels, users)
    }

    fn broadcast_state(&self) {
        let (channels, users) = self.snapshot_lists();
        for c in self.clients.values() {
            c.send_or_drop(ServerControlMsg::StateUpdated {
                channels: channels.clone(),
                users: users.clone(),
            });
        }
    }

    fn broadcast_notice(&self, text: impl Into<String>) {
        let msg = ServerControlMsg::Notice { text: text.into() };
        for c in self.clients.values() {
            c.send_or_drop(msg.clone());
        }
    }

    fn save_channels(&self) {
        let list: Vec<PersistedChannel> = self.channels.values().map(|c| c.meta.clone()).collect();
        if let Ok(json) = serde_json::to_string_pretty(&list) {
            if let Err(err) = std::fs::write(&self.channels_path, json) {
                eprintln!("Failed to save {}: {err}", self.channels_path.display());
            }
        }
    }

    fn save_admins(&self) {
        let list: Vec<&String> = self.admin_identities.iter().collect();
        if let Ok(json) = serde_json::to_string_pretty(&list) {
            let _ = std::fs::write(&self.admins_path, json);
        }
    }

    fn save_bans(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.bans) {
            let _ = std::fs::write(&self.bans_path, json);
        }
    }
}

fn default_channels(tr: &i18n::Translator) -> Vec<PersistedChannel> {
    vec![
        PersistedChannel {
            id: 1,
            name: "Lobby".into(),
            desc: tr.t("ch.lobby.desc"),
            password_hash: None,
            is_default: true,
            max_users: 0,
        },
        PersistedChannel {
            id: 2,
            name: tr.t("ch.talk1.name"),
            desc: tr.t("ch.talk1.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
        },
        PersistedChannel {
            id: 3,
            name: tr.t("ch.talk2.name"),
            desc: tr.t("ch.talk2.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
        },
        PersistedChannel {
            id: 4,
            name: "Squad".into(),
            desc: tr.t("ch.squad.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
        },
        PersistedChannel {
            id: 5,
            name: tr.t("ch.afk.name"),
            desc: tr.t("ch.afk.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
        },
    ]
}

fn load_channels(path: &Path, tr: &i18n::Translator) -> BTreeMap<u16, ChannelRecord> {
    let loaded: Vec<PersistedChannel> = if path.exists() {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .filter(|v: &Vec<PersistedChannel>| !v.is_empty())
            .unwrap_or_else(|| default_channels(tr))
    } else {
        default_channels(tr)
    };

    let mut map = BTreeMap::new();
    for mut ch in loaded {
        if ch.id == DEFAULT_ROOM_ID {
            ch.is_default = true;
            ch.password_hash = None;
        }
        map.insert(
            ch.id,
            ChannelRecord {
                meta: ch,
                history: VecDeque::new(),
            },
        );
    }

    if !map.contains_key(&DEFAULT_ROOM_ID) {
        let lobby = default_channels(tr).remove(0);
        map.insert(
            DEFAULT_ROOM_ID,
            ChannelRecord {
                meta: lobby,
                history: VecDeque::new(),
            },
        );
    }
    map
}

fn load_admins(path: &Path) -> HashSet<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

fn load_bans(path: &Path) -> BanList {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<BanList>(&s).ok())
        .unwrap_or_default()
}

fn sanitize_str(input: &str, max_chars: usize) -> String {
    input
        .trim()
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max_chars)
        .collect()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn validate_image_strict(url: &str) -> Result<(), &'static str> {
    let Some((kind, payload)) = protocol::split_image_data_url(url) else {
        return Err("err.img_unsupported");
    };
    let raw = BASE64.decode(payload).map_err(|_| "err.img_base64")?;
    if raw.len() > MAX_IMAGE_RAW_BYTES {
        return Err("err.img_too_big");
    }

    let magic_ok = match kind {
        "png" => raw.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpeg" => raw.len() >= 3 && raw[0] == 0xFF && raw[1] == 0xD8 && raw[2] == 0xFF,
        "gif" => raw.starts_with(b"GIF87a") || raw.starts_with(b"GIF89a"),
        "webp" => raw.len() >= 12 && &raw[0..4] == b"RIFF" && &raw[8..12] == b"WEBP",
        _ => false,
    };
    if !magic_ok {
        return Err("err.img_magic");
    }

    let size = imagesize::blob_size(&raw).map_err(|_| "err.img_dims_read")?;
    let pixels = (size.width as u64).saturating_mul(size.height as u64);
    if size.width == 0
        || size.height == 0
        || size.width > MAX_IMAGE_DIMENSION
        || size.height > MAX_IMAGE_DIMENSION
        || pixels > MAX_IMAGE_PIXELS
    {
        return Err("err.img_dims_limit");
    }

    Ok(())
}

async fn handle_client(
    incoming: quinn::Incoming,
    state: Arc<Mutex<ServerState>>,
    _guard: ConnGuard,
) {
    let tr = Arc::clone(&lock_state(&state).tr);

    let conn = match incoming.await {
        Ok(c) => c,
        Err(_) => return,
    };
    let remote = conn.remote_address();
    let remote_ip = remote.ip();

    let (mut send, mut recv) =
        match tokio::time::timeout(Duration::from_secs(10), conn.open_bi()).await {
            Ok(Ok(pair)) => pair,
            _ => {
                conn.close(1u32.into(), b"no control stream");
                return;
            }
        };

    let Ok(challenge) = net::random_bytes::<32>() else {
        conn.close(1u32.into(), b"rng error");
        return;
    };
    if tokio::time::timeout(
        Duration::from_secs(5),
        net::send_control(
            &mut send,
            &ServerControlMsg::AuthChallenge {
                challenge_hex: net::hex_encode(&challenge),
            },
        ),
    )
    .await
    .is_err()
    {
        conn.close(1u32.into(), b"challenge failed");
        return;
    }

    let hello = match tokio::time::timeout(
        Duration::from_secs(10),
        net::recv_control::<ClientControlMsg>(&mut recv),
    )
    .await
    {
        Ok(Ok(ClientControlMsg::Hello {
            nick,
            public_key_hex,
            signature_hex,
            muted,
            deafened,
            password,
        })) => (nick, public_key_hex, signature_hex, muted, deafened, password),
                _ => {
            conn.close(2u32.into(), b"expected hello");
            return;
        }
    };
    {
        let st = lock_state(&state);
        if !st.server_password.is_empty() {
            let provided = hello.5.as_deref().unwrap_or("").trim();
            if !net::constant_time_eq(provided.as_bytes(), st.server_password.as_bytes()) {
                conn.close(3u32.into(), b"invalid server password");
                return;
            }
        }
        if st.max_clients > 0 && st.clients.len() >= st.max_clients as usize {
            conn.close(4u32.into(), b"server full");
            return;
        }
    }

    let identity_id = match net::verify_challenge_signature(&hello.1, &challenge, &hello.2) {
        Ok(id) => id,
        Err(_) => {
            lock_state(&state).log(tr.tf("log.auth_invalid_sig", &[("remote", &remote.to_string())]));
            let _ = net::send_control(
                &mut send,
                &ServerControlMsg::Error {
                    message: tr.t("err.invalid_sig"),
                },
            )
            .await;
            conn.close(2u32.into(), b"invalid signature");
            return;
        }
    };

    let is_banned = {
        let st = lock_state(&state);
        st.bans.ips.contains(&remote_ip) || st.bans.identities.contains(&identity_id)
    };
    if is_banned {
        let _ = net::send_control(
            &mut send,
            &ServerControlMsg::Error {
                message: tr.t("err.banned"),
            },
        )
        .await;
        tokio::time::sleep(Duration::from_millis(80)).await;
        conn.close(5u32.into(), b"banned");
        return;
    }

    let (ctrl_tx, mut ctrl_rx) = mpsc::channel::<ServerControlMsg>(CLIENT_OUTBOUND_QUEUE);
    let writer_conn = conn.clone();
    let writer_task = tokio::spawn(async move {
        while let Some(msg) = ctrl_rx.recv().await {
            if tokio::time::timeout(Duration::from_secs(10), net::send_control(&mut send, &msg))
                .await
                .is_err()
            {
                writer_conn.close(4u32.into(), b"write timeout");
                break;
            }
        }
        let _ = send.finish();
    });

    let (user_id, assigned_nick) = {
        let mut st = lock_state(&state);
        let uid = st.next_user_id;
        st.next_user_id = st.next_user_id.saturating_add(1);

        let clean_nick = {
            let s = sanitize_str(&hello.0, MAX_NICK_LEN).replace('\n', " ");
            if s.is_empty() {
                tr.tf("user.default_nick", &[("id", &uid.to_string())])
            } else {
                s
            }
        };
        let is_admin = st.admin_identities.contains(&identity_id);

        st.clients.insert(
            uid,
            ClientHandle {
                user_id: uid,
                identity_id: identity_id.clone(),
                remote_ip,
                nick: clean_nick.clone(),
                room_id: DEFAULT_ROOM_ID,
                muted: hello.3,
                deafened: hello.4,
                is_admin,
                conn: conn.clone(),
                ctrl_tx: ctrl_tx.clone(),
            },
        );

        let (channels, users) = st.snapshot_lists();
        let server_history: Vec<ChatMessage> = st.server_history.iter().cloned().collect();
        let channel_history: Vec<ChatMessage> = st
            .channels
            .get(&DEFAULT_ROOM_ID)
            .map(|c| c.history.iter().cloned().collect())
            .unwrap_or_default();

        let welcome = ServerControlMsg::Welcome {
            user_id: uid,
            identity_id: identity_id.clone(),
            nick: clean_nick.clone(),
            server_name: st.server_name.clone(),
            server_info: st.server_info.clone(),
            max_clients: st.max_clients,
            room_id: DEFAULT_ROOM_ID,
            channels,
            users,
            server_history,
            channel_history,
        };
        let _ = ctrl_tx.try_send(welcome);
        st.broadcast_state();
        st.broadcast_notice(tr.tf("notice.joined", &[("nick", &clean_nick)]));
        st.log(format!("[+] #{uid} {clean_nick}"));
        (uid, clean_nick)
    };

    let dgram_conn = conn.clone();
    let dgram_state = Arc::clone(&state);
    let dgram_tr = Arc::clone(&tr);
    let dgram_task = tokio::spawn(async move {
        let mut out = [0u8; MAX_UDP_PACKET];
        let mut voice_rl = RateWindow::new(75, Duration::from_secs(1));
        while let Ok(data) = dgram_conn.read_datagram().await {
            let count = voice_rl.check();
            if count > 300 {
                lock_state(&dgram_state).log(dgram_tr.tf(
                    "log.dos_voice_flood",
                    &[
                        ("id", &user_id.to_string()),
                        ("remote", &remote.to_string()),
                    ],
                ));
                dgram_conn.close(6u32.into(), b"voice flood");
                break;
            }
            if count > 75 {
                continue;
            }

            let Ok((mut header, payload)) = protocol::decode(&data) else {
                continue;
            };
            if header.packet_type != PacketType::Voice {
                continue;
            }

            let (room_id, targets): (u16, Vec<quinn::Connection>) = {
                let st = lock_state(&dgram_state);
                let Some(me) = st.clients.get(&user_id) else {
                    break;
                };
                if me.muted || me.deafened {
                    continue;
                }
                let room = me.room_id;
                let peers = st
                    .clients
                    .values()
                    .filter(|c| c.user_id != user_id && c.room_id == room && !c.deafened)
                    .map(|c| c.conn.clone())
                    .collect();
                (room, peers)
            };

            if targets.is_empty() {
                continue;
            }
            header.sender_id = user_id;
            header.room_id = room_id;

            let Ok(len) = protocol::encode(&header, payload, &mut out) else {
                continue;
            };
            let pkt = Bytes::copy_from_slice(&out[..len]);
            for target in targets {
                let _ = target.send_datagram(pkt.clone());
            }
        }
    });

    let mut ctrl_rl = RateWindow::new(25, Duration::from_secs(5));
    let mut chat_rl = RateWindow::new(5, Duration::from_secs(5));
    let mut img_rl = RateWindow::new(2, Duration::from_secs(15));
    let uid_str = user_id.to_string();

    while let Ok(msg) = net::recv_control::<ClientControlMsg>(&mut recv).await {
        if !ctrl_rl.allow() {
            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                message: tr.t("err.rate_limit"),
            });
            continue;
        }

        match msg {
            ClientControlMsg::Hello { .. } => {}
            ClientControlMsg::ClaimAdmin { token } => {
                let mut st = lock_state(&state);
                if st.is_auth_locked(remote_ip) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.auth_locked"),
                    });
                    continue;
                }
                if net::constant_time_eq(token.trim().as_bytes(), st.admin_token.as_bytes()) {
                    let newly_granted = if let Some(c) = st.clients.get_mut(&user_id) {
                        let prev = c.is_admin;
                        c.is_admin = true;
                        !prev
                    } else {
                        false
                    };
                    if st.admin_identities.insert(identity_id.clone()) {
                        st.save_admins();
                    }
                    if newly_granted {
                        st.log(tr.tf(
                            "log.admin_granted",
                            &[("id", &uid_str), ("nick", &assigned_nick)],
                        ));
                        st.broadcast_state();
                        st.broadcast_notice(
                            tr.tf("notice.admin_granted", &[("nick", &assigned_nick)]),
                        );
                    }
                } else {
                    st.record_auth_failure(remote_ip);
                    st.log(tr.tf(
                        "log.admin_bad_token",
                        &[
                            ("id", &uid_str),
                            ("nick", &assigned_nick),
                            ("remote", &remote.to_string()),
                        ],
                    ));
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.invalid_admin_token"),
                    });
                }
            }
            ClientControlMsg::SwitchRoom { room_id, password } => {
                let (caller_is_admin, stored_hash, auth_locked) = {
                    let mut st = lock_state(&state);
                    let locked = st.is_auth_locked(remote_ip);
                    let admin = st.is_admin(user_id);
                    let hash = st
                        .channels
                        .get(&room_id)
                        .and_then(|c| c.meta.password_hash.clone());
                    (admin, hash, locked)
                };

                if !caller_is_admin {
                    if let Some(expected_hash) = stored_hash {
                        if auth_locked {
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t("err.pw_locked"),
                            });
                            continue;
                        }
                        let provided = password.unwrap_or_default();
                        let ok = tokio::task::spawn_blocking(move || {
                            net::verify_channel_password(room_id, &provided, &expected_hash)
                        })
                        .await
                        .unwrap_or(false);

                        if !ok {
                            let mut st = lock_state(&state);
                            st.record_auth_failure(remote_ip);
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t("err.wrong_password"),
                            });
                            continue;
                        }
                    }
                }

                let mut st = lock_state(&state);
                let Some(ch) = st.channels.get(&room_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                };

                if !caller_is_admin && ch.meta.max_users > 0 {
                    let current_count = st
                        .clients
                        .values()
                        .filter(|c| c.room_id == room_id && c.user_id != user_id)
                        .count();
                    if current_count >= ch.meta.max_users as usize {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.channel_full"),
                        });
                        continue;
                    }
                }

                let ch_name = ch.meta.name.clone();
                let history: Vec<ChatMessage> = ch.history.iter().cloned().collect();
                let moved = if let Some(client) = st.clients.get_mut(&user_id) {
                    if client.room_id != room_id {
                        client.room_id = room_id;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };

                if moved {
                    st.log(format!("[->] #{user_id} {assigned_nick} => #{room_id} {ch_name}"));
                    let _ = ctrl_tx.try_send(ServerControlMsg::JoinedRoom { room_id, history });
                    st.broadcast_state();
                    st.broadcast_notice(tr.tf(
                        "notice.moved_self",
                        &[("nick", &assigned_nick), ("channel", &ch_name)],
                    ));
                }
            }
            ClientControlMsg::CreateChannel {
                name,
                desc,
                password,
                max_users,
            } => {
                {
                    let st = lock_state(&state);
                    if !st.is_admin(user_id) {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.admin_create_ch"),
                        });
                        continue;
                    }
                    if st.channels.len() >= MAX_CHANNELS {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.channel_limit"),
                        });
                        continue;
                    }
                }

                let clean_name = sanitize_str(&name, MAX_CHANNEL_NAME_LEN).replace('\n', " ");
                if clean_name.is_empty() {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_empty_name"),
                    });
                    continue;
                }
                let clean_desc = sanitize_str(&desc, MAX_CHANNEL_DESC_LEN).replace('\n', " ");

                let pw_plain = password
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty());
                let pw_hash = match pw_plain {
                    Some(pw) => match tokio::task::spawn_blocking(move || {
                        net::hash_channel_password(&pw)
                    })
                    .await
                    {
                        Ok(Ok(h)) => Some(h),
                        _ => {
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t("err.pw_hash_failed"),
                            });
                            continue;
                        }
                    },
                    None => None,
                };

                let mut st = lock_state(&state);
                if !st.is_admin(user_id) || st.channels.len() >= MAX_CHANNELS {
                    continue;
                }
                let next_id = st.channels.keys().copied().max().unwrap_or(1).saturating_add(1);
                st.channels.insert(
                    next_id,
                    ChannelRecord {
                        meta: PersistedChannel {
                            id: next_id,
                            name: clean_name.clone(),
                            desc: clean_desc,
                            password_hash: pw_hash,
                            is_default: false,
                            max_users,
                        },
                        history: VecDeque::new(),
                    },
                );
                st.save_channels();
                st.broadcast_state();
                st.broadcast_notice(tr.tf(
                    "notice.ch_created",
                    &[("nick", &assigned_nick), ("channel", &clean_name)],
                ));
                st.log(tr.tf(
                    "log.ch_created",
                    &[
                        ("id", &uid_str),
                        ("nick", &assigned_nick),
                        ("ch_id", &next_id.to_string()),
                        ("channel", &clean_name),
                    ],
                ));
            }
            ClientControlMsg::DeleteChannel { room_id } => {
                let mut st = lock_state(&state);
                if !st.is_admin(user_id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_delete_ch"),
                    });
                    continue;
                }
                let Some(ch) = st.channels.get(&room_id) else {
                    continue;
                };
                if ch.meta.is_default || room_id == DEFAULT_ROOM_ID {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.delete_default_ch"),
                    });
                    continue;
                }
                let removed_name = ch.meta.name.clone();
                let lobby_history: Vec<ChatMessage> = st
                    .channels
                    .get(&DEFAULT_ROOM_ID)
                    .map(|c| c.history.iter().cloned().collect())
                    .unwrap_or_default();

                for client in st.clients.values_mut().filter(|c| c.room_id == room_id) {
                    client.room_id = DEFAULT_ROOM_ID;
                    client.send_or_drop(ServerControlMsg::JoinedRoom {
                        room_id: DEFAULT_ROOM_ID,
                        history: lobby_history.clone(),
                    });
                }

                st.channels.remove(&room_id);
                st.save_channels();
                st.broadcast_state();
                st.broadcast_notice(tr.tf(
                    "notice.ch_deleted",
                    &[("nick", &assigned_nick), ("channel", &removed_name)],
                ));
                st.log(tr.tf(
                    "log.ch_deleted",
                    &[
                        ("id", &uid_str),
                        ("nick", &assigned_nick),
                        ("ch_id", &room_id.to_string()),
                        ("channel", &removed_name),
                    ],
                ));
            }
            ClientControlMsg::KickUser {
                target_user_id,
                reason,
            } => {
                let mut st = lock_state(&state);
                if !st.is_admin(user_id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_kick"),
                    });
                    continue;
                }
                if target_user_id == user_id {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.kick_self"),
                    });
                    continue;
                }
                let Some(target) = st.clients.get(&target_user_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                    continue;
                };

                let clean_reason = reason
                    .map(|r| sanitize_str(&r, MAX_KICK_REASON_LEN).replace('\n', " "))
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| tr.t("reason.kicked_admin"));

                let target_nick = target.nick.clone();
                let target_conn = target.conn.clone();
                target.send_or_drop(ServerControlMsg::Kicked {
                    reason: clean_reason.clone(),
                });

                st.log(tr.tf(
                    "log.kicked",
                    &[
                        ("id", &uid_str),
                        ("nick", &assigned_nick),
                        ("target_id", &target_user_id.to_string()),
                        ("target_nick", &target_nick),
                        ("reason", &clean_reason),
                    ],
                ));
                st.broadcast_notice(tr.tf(
                    "notice.kicked",
                    &[
                        ("target_nick", &target_nick),
                        ("nick", &assigned_nick),
                        ("reason", &clean_reason),
                    ],
                ));

                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    target_conn.close(3u32.into(), b"kicked");
                });
            }
            ClientControlMsg::BanUser {
                target_user_id,
                reason,
            } => {
                let mut st = lock_state(&state);
                if !st.is_admin(user_id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_ban"),
                    });
                    continue;
                }
                if target_user_id == user_id {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.ban_self"),
                    });
                    continue;
                }
                let Some(target) = st.clients.get(&target_user_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                    continue;
                };

                let clean_reason = reason
                    .map(|r| sanitize_str(&r, MAX_KICK_REASON_LEN).replace('\n', " "))
                    .filter(|r| !r.is_empty())
                    .unwrap_or_else(|| tr.t("reason.banned_admin"));

                let target_nick = target.nick.clone();
                let target_ip = target.remote_ip;
                let target_key = target.identity_id.clone();
                let target_conn = target.conn.clone();

                target.send_or_drop(ServerControlMsg::Kicked {
                    reason: format!("BAN: {clean_reason}"),
                });

                st.bans.ips.insert(target_ip);
                st.bans.identities.insert(target_key.clone());
                st.admin_identities.remove(&target_key);
                st.save_bans();
                st.save_admins();

                st.log(tr.tf(
                    "log.banned",
                    &[
                        ("id", &uid_str),
                        ("nick", &assigned_nick),
                        ("target_id", &target_user_id.to_string()),
                        ("target_nick", &target_nick),
                        ("reason", &clean_reason),
                    ],
                ));
                st.broadcast_notice(tr.tf(
                    "notice.banned",
                    &[
                        ("target_nick", &target_nick),
                        ("nick", &assigned_nick),
                        ("reason", &clean_reason),
                    ],
                ));

                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    target_conn.close(5u32.into(), b"banned");
                });
            }
            ClientControlMsg::MoveUser {
                target_user_id,
                room_id,
            } => {
                let mut st = lock_state(&state);
                if !st.is_admin(user_id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_move"),
                    });
                    continue;
                }
                let Some(ch) = st.channels.get(&room_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.target_ch_not_found"),
                    });
                    continue;
                };
                let ch_name = ch.meta.name.clone();
                let history: Vec<ChatMessage> = ch.history.iter().cloned().collect();

                let moved_info = if let Some(target) = st.clients.get_mut(&target_user_id) {
                    if target.room_id != room_id {
                        target.room_id = room_id;
                        target.send_or_drop(ServerControlMsg::JoinedRoom { room_id, history });
                        Some(target.nick.clone())
                    } else {
                        None
                    }
                } else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                    None
                };

                if let Some(target_nick) = moved_info {
                    st.log(tr.tf(
                        "log.moved",
                        &[
                            ("id", &uid_str),
                            ("nick", &assigned_nick),
                            ("target_id", &target_user_id.to_string()),
                            ("target_nick", &target_nick),
                            ("ch_id", &room_id.to_string()),
                            ("channel", &ch_name),
                        ],
                    ));
                    st.broadcast_state();
                    st.broadcast_notice(tr.tf(
                        "notice.moved_by_admin",
                        &[
                            ("nick", &assigned_nick),
                            ("target_nick", &target_nick),
                            ("channel", &ch_name),
                        ],
                    ));
                }
            }
            ClientControlMsg::SetStatus { muted, deafened } => {
                let mut st = lock_state(&state);
                if let Some(client) = st.clients.get_mut(&user_id) {
                    if client.muted != muted || client.deafened != deafened {
                        client.muted = muted;
                        client.deafened = deafened;
                        st.broadcast_state();
                    }
                }
            }
            ClientControlMsg::PokeUser {
                target_user_id,
                message,
            } => {
                if !chat_rl.allow() {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.chat_rate_limit"),
                    });
                    continue;
                }
                if target_user_id == user_id {
                    continue;
                }
                let clean_msg = sanitize_str(&message, 120);
                let st = lock_state(&state);
                if let Some(target) = st.clients.get(&target_user_id) {
                    target.send_or_drop(ServerControlMsg::Poked {
                        from_user_id: user_id,
                        from_nick: assigned_nick.clone(),
                        message: clean_msg,
                    });
                } else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                }
            }
            ClientControlMsg::SendChat {
                scope,
                text,
                image_data_url,
                image_name,
            } => {
                if !chat_rl.allow() {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.chat_rate_limit"),
                    });
                    continue;
                }
                let clean_text = sanitize_str(&text, MAX_CHAT_TEXT_LEN);
                let valid_image = match image_data_url {
                    Some(url) => {
                        if !img_rl.allow() {
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t("err.img_rate_limit"),
                            });
                            continue;
                        }
                        if let Err(err_key) = validate_image_strict(&url) {
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t(err_key),
                            });
                            continue;
                        }
                        Some(url)
                    }
                    None => None,
                };
                if clean_text.is_empty() && valid_image.is_none() {
                    continue;
                }
                let clean_img_name = image_name.map(|n| sanitize_str(&n, 80).replace('\n', " "));

                let mut st = lock_state(&state);
                let Some(sender_room) = st.clients.get(&user_id).map(|c| c.room_id) else {
                    break;
                };
                let msg_id = st.next_msg_id;
                st.next_msg_id = st.next_msg_id.saturating_add(1);

                let chat = ChatMessage {
                    id: msg_id,
                    scope,
                    room_id: sender_room,
                    sender_id: user_id,
                    sender_nick: assigned_nick.clone(),
                    text: clean_text,
                    image_data_url: valid_image,
                    image_name: clean_img_name,
                    timestamp_ms: now_ms(),
                };

                match scope {
                    ChatScope::Server => {
                        if st.server_history.len() >= MAX_HISTORY {
                            st.server_history.pop_front();
                        }
                        st.server_history.push_back(chat.clone());
                        let pkt = ServerControlMsg::ChatBroadcast(chat);
                        for c in st.clients.values() {
                            c.send_or_drop(pkt.clone());
                        }
                    }
                    ChatScope::Channel => {
                        if let Some(ch) = st.channels.get_mut(&sender_room) {
                            if ch.history.len() >= MAX_HISTORY {
                                ch.history.pop_front();
                            }
                            ch.history.push_back(chat.clone());
                        }
                        let pkt = ServerControlMsg::ChatBroadcast(chat);
                        for c in st.clients.values().filter(|c| c.room_id == sender_room) {
                            c.send_or_drop(pkt.clone());
                        }
                    }
                }
            }
        }
    }

    dgram_task.abort();
    {
        let mut st = lock_state(&state);
        st.clients.remove(&user_id);
        st.broadcast_state();
        st.broadcast_notice(tr.tf("notice.left", &[("nick", &assigned_nick)]));
        st.log(format!("[-] #{user_id} {assigned_nick}"));
    }
    drop(ctrl_tx);
    let _ = writer_task.await;
    conn.close(0u32.into(), b"disconnected");
}

impl ServerHandle {
    pub async fn start(opts: ServerOptions) -> anyhow::Result<Self> {
        if !opts.data_dir.as_os_str().is_empty() && opts.data_dir != Path::new(".") {
            std::fs::create_dir_all(&opts.data_dir)?;
        }

        let lang = std::env::var("SQUADTALK_LANG").unwrap_or_else(|_| "en".to_string());
        let tr = Arc::new(i18n::Translator::load(&lang, Some(&opts.data_dir)));

        let cert_path = opts.data_dir.join(CERT_FILE);
        let key_path = opts.data_dir.join(KEY_FILE);
        let token_path = opts.data_dir.join(ADMIN_TOKEN_FILE);
        let channels_path = opts.data_dir.join(CHANNELS_FILE);
        let admins_path = opts.data_dir.join(ADMINS_FILE);
        let bans_path = opts.data_dir.join(BANS_FILE);
        let server_info_path = opts.data_dir.join(SERVER_INFO_FILE);
        let server_meta = load_or_create_server_meta(&server_info_path);

        let (cert_chain, key_der, fingerprint) =
            net::load_or_create_server_cert(&cert_path, &key_path)?;
        let endpoint = net::build_server_endpoint(opts.bind_addr, cert_chain, key_der)?;
        let local_addr = endpoint.local_addr()?;

        let admin_token = match opts.admin_token_override {
            Some(val) if !val.trim().is_empty() => val.trim().to_string(),
            _ => match std::env::var("VOICEAPP_ADMIN_TOKEN") {
                Ok(val) if !val.trim().is_empty() => val.trim().to_string(),
                _ => net::load_or_create_admin_token(&token_path)?,
            },
        };

        let channels = load_channels(&channels_path, &tr);
        let admin_identities = load_admins(&admins_path);
        let bans = load_bans(&bans_path);

        let state = Arc::new(Mutex::new(ServerState {
            running: true,
            print_stdout: opts.print_stdout,
            tr: Arc::clone(&tr),
            next_user_id: 1,
            next_msg_id: 1,
            next_log_seq: 0,
            server_name: server_meta.name,
            server_info: server_meta.info,
            max_clients: server_meta.max_clients,
            server_password: server_meta.password.trim().to_string(),
            admin_token: admin_token.clone(),
            admin_identities,
            bans,
            total_conns: 0,
            ip_conns: HashMap::new(),
            auth_failures: HashMap::new(),
            channels,
            clients: HashMap::new(),
            server_history: VecDeque::new(),
            logs: VecDeque::new(),
            channels_path,
            admins_path,
            bans_path,
        }));

        {
            let mut st = lock_state(&state);
            st.log(tr.tf("server.started", &[("addr", &local_addr.to_string())]));
            st.log(tr.t("server.tls_loaded"));
        }

        let shutdown = Arc::new(Notify::new());
        let accept_endpoint = endpoint.clone();
        let accept_state = Arc::clone(&state);
        let accept_shutdown = Arc::clone(&shutdown);

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = accept_shutdown.notified() => {
                        break;
                    }
                    incoming_opt = accept_endpoint.accept() => {
                        let Some(incoming) = incoming_opt else {
                            break;
                        };
                        let remote_ip = incoming.remote_address().ip();

                        if !incoming.remote_address_validated() {
                            let _ = incoming.retry();
                            continue;
                        }

                        let allowed = {
                            let mut st = lock_state(&accept_state);
                            let ip_count = st.ip_conns.get(&remote_ip).copied().unwrap_or(0);
                            if !st.running
                                || st.bans.ips.contains(&remote_ip)
                                || st.total_conns >= MAX_TOTAL_CONNS
                                || ip_count >= MAX_CONNS_PER_IP
                            {
                                false
                            } else {
                                st.total_conns += 1;
                                *st.ip_conns.entry(remote_ip).or_insert(0) += 1;
                                true
                            }
                        };

                        if !allowed {
                            incoming.refuse();
                            continue;
                        }

                        let guard = ConnGuard {
                            state: Arc::clone(&accept_state),
                            ip: remote_ip,
                        };
                        let st = Arc::clone(&accept_state);
                        tokio::spawn(handle_client(incoming, st, guard));
                    }
                }
            }
            lock_state(&accept_state).running = false;
        });

        Ok(Self {
            local_addr,
            fingerprint,
            admin_token,
            endpoint,
            state,
            shutdown,
            runtime: tokio::runtime::Handle::current(),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn admin_token(&self) -> &str {
        &self.admin_token
    }

    pub fn snapshot(&self) -> ServerSnapshot {
        let st = lock_state(&self.state);
        let channels = st.channels.values().map(ChannelRecord::to_info).collect();
        let mut users: Vec<ConnectedClientSummary> =
            st.clients.values().map(ClientHandle::to_summary).collect();
        users.sort_by_key(|u| u.user_id);

        let mut banned_ips: Vec<String> = st.bans.ips.iter().map(|ip| ip.to_string()).collect();
        banned_ips.sort();

        let mut banned_identities: Vec<String> = st.bans.identities.iter().cloned().collect();
        banned_identities.sort();

        ServerSnapshot {
            running: st.running,
            bind_addr: self.local_addr.to_string(),
            fingerprint: self.fingerprint.clone(),
            admin_token: self.admin_token.clone(),
            channels,
            users,
            banned_ips,
            banned_identities,
            logs: st.logs.iter().cloned().collect(),
        }
    }

    pub fn kick_user(&self, target_user_id: u32, reason: Option<String>) -> Result<(), String> {
        let mut st = lock_state(&self.state);
        let tr = Arc::clone(&st.tr);
        let Some(target) = st.clients.get(&target_user_id) else {
            return Err(tr.t("err.user_not_found"));
        };
        let clean_reason = reason
            .map(|r| sanitize_str(&r, MAX_KICK_REASON_LEN).replace('\n', " "))
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| tr.t("reason.kicked_console"));

        let target_nick = target.nick.clone();
        let target_conn = target.conn.clone();
        target.send_or_drop(ServerControlMsg::Kicked {
            reason: clean_reason.clone(),
        });
        st.log(tr.tf(
            "log.kicked_console",
            &[
                ("target_id", &target_user_id.to_string()),
                ("target_nick", &target_nick),
                ("reason", &clean_reason),
            ],
        ));
        st.broadcast_notice(tr.tf(
            "notice.kicked_console",
            &[("target_nick", &target_nick), ("reason", &clean_reason)],
        ));

        self.runtime.spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            target_conn.close(3u32.into(), b"kicked");
        });
        Ok(())
    }

    pub fn ban_user(&self, target_user_id: u32, reason: Option<String>) -> Result<(), String> {
        let mut st = lock_state(&self.state);
        let tr = Arc::clone(&st.tr);
        let Some(target) = st.clients.get(&target_user_id) else {
            return Err(tr.t("err.user_not_found"));
        };
        let clean_reason = reason
            .map(|r| sanitize_str(&r, MAX_KICK_REASON_LEN).replace('\n', " "))
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| tr.t("reason.banned_console"));

        let target_nick = target.nick.clone();
        let target_ip = target.remote_ip;
        let target_key = target.identity_id.clone();
        let target_conn = target.conn.clone();

        target.send_or_drop(ServerControlMsg::Kicked {
            reason: format!("BAN: {clean_reason}"),
        });

        st.bans.ips.insert(target_ip);
        st.bans.identities.insert(target_key.clone());
        st.admin_identities.remove(&target_key);
        st.save_bans();
        st.save_admins();

        st.log(tr.tf(
            "log.banned_console",
            &[
                ("target_id", &target_user_id.to_string()),
                ("target_nick", &target_nick),
                ("reason", &clean_reason),
            ],
        ));
        st.broadcast_notice(tr.tf(
            "notice.banned_console",
            &[("target_nick", &target_nick), ("reason", &clean_reason)],
        ));

        self.runtime.spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            target_conn.close(5u32.into(), b"banned");
        });
        Ok(())
    }

    pub fn unban_ip(&self, ip_str: &str) -> Result<(), String> {
        let mut st = lock_state(&self.state);
        let tr = Arc::clone(&st.tr);
        let ip: IpAddr = ip_str
            .trim()
            .parse()
            .map_err(|_| tr.t("err.invalid_ip"))?;
        if st.bans.ips.remove(&ip) {
            st.save_bans();
            st.log(tr.tf("log.unban_ip", &[("ip", &ip.to_string())]));
        }
        Ok(())
    }

    pub fn unban_identity(&self, identity_id: &str) -> Result<(), String> {
        let key = identity_id.trim();
        let mut st = lock_state(&self.state);
        let tr = Arc::clone(&st.tr);
        if st.bans.identities.remove(key) {
            st.save_bans();
            st.log(tr.tf("log.unban_key", &[("key", key)]));
        }
        Ok(())
    }

    pub fn stop(&self) {
        let conns: Vec<quinn::Connection> = {
            let mut st = lock_state(&self.state);
            if !st.running {
                return;
            }
            st.running = false;
            let msg = st.tr.t("server.stopping");
            st.log(msg);
            st.clients.values().map(|c| c.conn.clone()).collect()
        };
        for c in conns {
            c.close(0u32.into(), b"server shutdown");
        }
        self.shutdown.notify_waiters();
        self.endpoint.close(0u32.into(), b"server shutdown");
    }
}