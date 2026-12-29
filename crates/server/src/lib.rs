use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod i18n;
pub mod update;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use bytes::Bytes;
use protocol::{
    ChannelInfo, ChatMessage, ChatScope, ClientControlMsg, PacketType, ServerControlMsg, UserInfo,
    MAX_CHANNEL_DESC_LEN, MAX_CHANNEL_NAME_LEN, MAX_CHAT_TEXT_LEN, MAX_IMAGE_DIMENSION,
    MAX_IMAGE_PIXELS, MAX_IMAGE_RAW_BYTES, MAX_KICK_REASON_LEN, MAX_NICK_LEN, MAX_UDP_PACKET,
    ServerRole,
    ChannelPermissions,
    ChannelInvite,
    AdminAuditEntry,
    ChatReaction,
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
const ADMIN_AUDIT_FILE: &str = "admin_audit.json";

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
    pub role: ServerRole,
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
    pub audit_logs: Vec<AdminAuditEntry>,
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
    #[serde(default)]
    min_role: ServerRole,
    #[serde(default)]
    parent_id: Option<u16>,
    #[serde(default)]
    permissions: ChannelPermissions,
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
            min_role: self.meta.min_role,
            parent_id: self.meta.parent_id,
            permissions: self.meta.permissions,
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
    role: ServerRole,
    admin_confirmed_until_ms: u64,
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
            role: self.role,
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
            role: self.role,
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
    admin_token_path: PathBuf,
    admin_identities: HashMap<String, ServerRole>,
    bans: BanList,
    timeouts: HashMap<String, u64>,
    warnings: HashMap<String, u32>,
    invites: HashMap<String, ChannelInvite>,
    total_conns: usize,
    ip_conns: HashMap<IpAddr, usize>,
    auth_failures: HashMap<IpAddr, (u32, Instant)>,
    channels: BTreeMap<u16, ChannelRecord>,
    clients: HashMap<u32, ClientHandle>,
    server_history: VecDeque<ChatMessage>,
    logs: VecDeque<ServerLogEntry>,
    audit_logs: VecDeque<AdminAuditEntry>,
    channels_path: PathBuf,
    admins_path: PathBuf,
    bans_path: PathBuf,
    audit_path: PathBuf,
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
    fn audit(
        &mut self,
        actor_user_id: u32,
        actor_nick: &str,
        action: &str,
        target: &str,
    ) {
        self.next_log_seq = self.next_log_seq.saturating_add(1);
        let entry = AdminAuditEntry {
            seq: self.next_log_seq,
            time_ms: now_ms(),
            actor_user_id,
            actor_nick: actor_nick.to_string(),
            action: action.to_string(),
            target: target.to_string(),
        };
        self.audit_logs.push_back(entry.clone());
        while self.audit_logs.len() > MAX_LOGS {
            self.audit_logs.pop_front();
        }
        if let Ok(json) = serde_json::to_string_pretty(
            &self.audit_logs.iter().cloned().collect::<Vec<_>>()
        ) {
            let _ = std::fs::write(&self.audit_path, json);
        }
    }
    fn channel_permission(&self, user_id: u32, room_id: u16, permission: &str) -> bool {
        let role = self.role(user_id);
        if role >= ServerRole::Administrator {
            return true;
        }
        let Some(channel) = self.channels.get(&room_id) else {
            return false;
        };
        if role < channel.meta.min_role {
            return false;
        }
        match permission {
            "join" => channel.meta.permissions.can_join,
            "speak" => channel.meta.permissions.can_speak,
            "chat" => channel.meta.permissions.can_chat,
            "mute" => role >= ServerRole::Moderator && channel.meta.permissions.can_mute,
            "move" => role >= ServerRole::Moderator && channel.meta.permissions.can_move,
            "manage" => role >= ServerRole::Administrator && channel.meta.permissions.can_manage,
            _ => false,
        }
    }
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

    fn role(&self, user_id: u32) -> ServerRole {
        self.clients
            .get(&user_id)
            .map(|c| c.role)
            .unwrap_or(ServerRole::User)
    }

    fn admin_confirmed(&self, user_id: u32) -> bool {
        self.clients
            .get(&user_id)
            .map(|c| c.role == ServerRole::Owner && c.admin_confirmed_until_ms > now_ms())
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
        if let Ok(json) = serde_json::to_string_pretty(&self.admin_identities) {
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
            min_role: ServerRole::User,
            parent_id: None,
            permissions: ChannelPermissions::default(),
        },
        PersistedChannel {
            id: 2,
            name: tr.t("ch.talk1.name"),
            desc: tr.t("ch.talk1.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
            min_role: ServerRole::User,
            parent_id: None,
            permissions: ChannelPermissions::default(),
        },
        PersistedChannel {
            id: 3,
            name: tr.t("ch.talk2.name"),
            desc: tr.t("ch.talk2.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
            min_role: ServerRole::User,
            parent_id: None,
            permissions: ChannelPermissions::default(),
        },
        PersistedChannel {
            id: 4,
            name: "Squad".into(),
            desc: tr.t("ch.squad.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
            min_role: ServerRole::User,
            parent_id: None,
            permissions: ChannelPermissions::default(),
        },
        PersistedChannel {
            id: 5,
            name: tr.t("ch.afk.name"),
            desc: tr.t("ch.afk.desc"),
            password_hash: None,
            is_default: false,
            max_users: 0,
            min_role: ServerRole::User,
            parent_id: None,
            permissions: ChannelPermissions::default(),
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

fn load_admins(path: &Path) -> HashMap<String, ServerRole> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    if let Ok(map) = serde_json::from_str::<HashMap<String, ServerRole>>(&text) {
        return map;
    }
    if let Ok(list) = serde_json::from_str::<Vec<String>>(&text) {
        return list
            .into_iter()
            .map(|identity| (identity, ServerRole::Administrator))
            .collect();
    }
    HashMap::new()
}

fn load_admin_audit(path: &Path) -> VecDeque<AdminAuditEntry> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<AdminAuditEntry>>(&s).ok())
        .map(VecDeque::from)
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

fn apply_chat_reaction(message: &mut ChatMessage, user_id: u32, emoji: &str) {
    if let Some(reaction) = message
        .reactions
        .iter_mut()
        .find(|reaction| reaction.user_id == user_id && reaction.emoji == emoji)
    {
        reaction.emoji.clear();
    } else if let Some(reaction) = message
        .reactions
        .iter_mut()
        .find(|reaction| reaction.user_id == user_id)
    {
        reaction.emoji = emoji.to_string();
    } else {
        message.reactions.push(ChatReaction {
            user_id,
            emoji: emoji.to_string(),
        });
    }
    message.reactions.retain(|reaction| !reaction.emoji.is_empty());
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
        let mut st = lock_state(&state);
        let now = now_ms();
        let timed_out = st.timeouts
            .get(&identity_id)
            .copied()
            .is_some_and(|until| until > now);
        if timed_out {
            true
        } else {
            st.timeouts.remove(&identity_id);
            st.bans.ips.contains(&remote_ip) || st.bans.identities.contains(&identity_id)
        }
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
        let role = st
            .admin_identities
            .get(&identity_id)
            .copied()
            .unwrap_or(ServerRole::User);
        let is_admin = role >= ServerRole::Moderator;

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
                role,
                admin_confirmed_until_ms: 0,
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
                if !st.channel_permission(user_id, room, "speak") {
                    continue;
                }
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
            ClientControlMsg::Ping { nonce, sent_at_ms } => {
                let _ = ctrl_tx.try_send(ServerControlMsg::Pong { nonce, sent_at_ms });
            }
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
                        let prev = c.role;
                        c.role = ServerRole::Owner;
                        c.is_admin = true;
                        prev != ServerRole::Owner
                    } else {
                        false
                    };
                    if st.admin_identities.insert(identity_id.clone(), ServerRole::Owner).is_none()
                    {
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
            ClientControlMsg::RotateAdminToken => {
                let mut st = lock_state(&state);
                if st.role(user_id) != ServerRole::Owner || !st.admin_confirmed(user_id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_role"),
                    });
                    continue;
                }
                let bytes = match net::random_bytes::<32>() {
                    Ok(bytes) => bytes,
                    Err(_) => continue,
                };
                let new_token = net::hex_encode(&bytes);
                st.admin_token = new_token.clone();
                if let Err(err) = std::fs::write(&st.admin_token_path, &new_token) {
                    eprintln!("Failed to save rotated admin token: {err}");
                }
                st.audit(
                    user_id,
                    &assigned_nick,
                    "ROTATE_ADMIN_TOKEN",
                    "server",
                );
                st.log(format!(
                    "[SECURITY] owner #{user_id} {assigned_nick} rotated the admin token"
                ));
                let _ = ctrl_tx.try_send(ServerControlMsg::Notice {
                    text: format!("New admin token: {new_token}"),
                });
            }
            ClientControlMsg::CheckServerUpdate => {
                let is_owner = lock_state(&state).role(user_id) == ServerRole::Owner;
                if !is_owner {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: "Only the server owner can manage updates.".to_string(),
                    });
                    continue;
                }
                let current = env!("CARGO_PKG_VERSION").to_string();
                match crate::update::latest_server_version().await {
                    Ok(latest) => {
                        let has_update = latest != current;
                        let _ = ctrl_tx.try_send(ServerControlMsg::ServerUpdateStatus {
                            current_version: current,
                            latest_version: latest,
                            has_update,
                            installed: false,
                            message: if has_update {
                                "A server update is available.".to_string()
                            } else {
                                "The server is up to date.".to_string()
                            },
                        });
                    }
                    Err(error) => {
                        let _ = ctrl_tx.try_send(ServerControlMsg::ServerUpdateStatus {
                            current_version: current,
                            latest_version: String::new(),
                            has_update: false,
                            installed: false,
                            message: error,
                        });
                    }
                }
            }
            ClientControlMsg::ApplyServerUpdate => {
                let is_owner = lock_state(&state).role(user_id) == ServerRole::Owner;
                let confirmed = lock_state(&state).admin_confirmed(user_id);
                if !is_owner || !confirmed {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: "Only the server owner can manage updates.".to_string(),
                    });
                    continue;
                }
                let current = env!("CARGO_PKG_VERSION").to_string();
                match crate::update::run_server_update(&current, false).await {
                    Ok(false) => {
                        let _ = ctrl_tx.try_send(ServerControlMsg::ServerUpdateStatus {
                            current_version: current,
                            latest_version: String::new(),
                            has_update: false,
                            installed: false,
                            message: "The server is already up to date.".to_string(),
                        });
                    }
                    Ok(true) => {
                        let latest = crate::update::latest_server_version()
                            .await
                            .unwrap_or_else(|_| "unknown".to_string());
                        let _ = ctrl_tx.try_send(ServerControlMsg::ServerUpdateStatus {
                            current_version: current,
                            latest_version: latest,
                            has_update: false,
                            installed: true,
                            message: "Update installed. Restarting the server…".to_string(),
                        });
                        lock_state(&state).audit(
                            user_id,
                            &assigned_nick,
                            "APPLY_SERVER_UPDATE",
                            "server",
                        );
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(750)).await;
                            if let Err(error) = crate::update::restart_server() {
                                eprintln!("[update] restart failed: {error}");
                            }
                        });
                    }
                    Err(error) => {
                        let _ = ctrl_tx.try_send(ServerControlMsg::ServerUpdateStatus {
                            current_version: current,
                            latest_version: String::new(),
                            has_update: false,
                            installed: false,
                            message: error,
                        });
                    }
                }
            }
            ClientControlMsg::ConfirmAdmin { token, operation } => {
                let mut st = lock_state(&state);
                if st.is_auth_locked(remote_ip) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.auth_locked"),
                    });
                    continue;
                }
                if net::constant_time_eq(token.trim().as_bytes(), st.admin_token.as_bytes()) {
                    let expires_at_ms = now_ms().saturating_add(15 * 60 * 1000);
                    if let Some(client) = st.clients.get_mut(&user_id) {
                        if client.role == ServerRole::Owner {
                            client.admin_confirmed_until_ms = expires_at_ms;
                            let clean_operation = sanitize_str(&operation, 64);
                            st.log(format!(
                                "[SECURITY] owner #{user_id} {assigned_nick} confirmed operation: {clean_operation}"
                            ));
                            st.audit(
                                user_id,
                                &assigned_nick,
                                "CONFIRM_ADMIN",
                                &clean_operation,
                            );
                            let _ = ctrl_tx.try_send(ServerControlMsg::AdminSessionConfirmed {
                                expires_at_ms,
                                operation: clean_operation,
                            });
                        }
                    }
                } else {
                    st.record_auth_failure(remote_ip);
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.invalid_admin_token"),
                    });
                }
            }
            ClientControlMsg::SetUserRole {
                target_user_id,
                role,
            } => {
                let mut st = lock_state(&state);
                if st.role(user_id) != ServerRole::Owner || !st.admin_confirmed(user_id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_role"),
                    });
                    continue;
                }
                if target_user_id == user_id {
                    continue;
                }
                let Some(target) = st.clients.get_mut(&target_user_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                    continue;
                };
                let target_key = target.identity_id.clone();
                target.role = role;
                target.is_admin = role >= ServerRole::Moderator;
                let target_nick = target.nick.clone();
                if role == ServerRole::User {
                    st.admin_identities.remove(&target_key);
                } else {
                    st.admin_identities.insert(target_key, role);
                }
                st.save_admins();
                st.audit(
                    user_id,
                    &assigned_nick,
                    "SET_USER_ROLE",
                    &format!("{target_nick}:#{target_user_id}:{role:?}"),
                );
                st.broadcast_state();
                st.broadcast_notice(format!(
                    "{}: {}",
                    tr.t("notice.role_changed"),
                    target_nick
                ));
            }
            ClientControlMsg::SwitchRoom { room_id, password, invite_code } => {
                let (caller_role, stored_hash, required_role, auth_locked) = {
                    let mut st = lock_state(&state);
                    let locked = st.is_auth_locked(remote_ip);
                    let role = st.role(user_id);
                    let hash = st
                        .channels
                        .get(&room_id)
                        .and_then(|c| c.meta.password_hash.clone());
                    let required_role = st
                        .channels
                        .get(&room_id)
                        .map(|c| c.meta.min_role)
                        .unwrap_or(ServerRole::User);
                    (role, hash, required_role, locked)
                };

                let (invite_valid, _invited_role) = if let Some(code) = invite_code.as_deref() {
                    let mut st = lock_state(&state);
                    let now = now_ms();
                    if let Some(invite) = st.invites.get_mut(code.trim()) {
                        let expired = invite.expires_at_ms.is_some_and(|expires| expires <= now);
                        let exhausted = invite.uses >= invite.max_uses;
                        if invite.room_id == room_id && !expired && !exhausted {
                            invite.uses = invite.uses.saturating_add(1);
                            let role = invite.role;
                            if let Some(client) = st.clients.get_mut(&user_id) {
                                if role > client.role {
                                    client.role = role;
                                    client.is_admin = role >= ServerRole::Moderator;
                                }
                            }
                            st.broadcast_state();
                            (true, role)
                        } else {
                            (false, ServerRole::User)
                        }
                    } else {
                        (false, ServerRole::User)
                    }
                } else {
                    (false, ServerRole::User)
                };

                if !invite_valid && caller_role < required_role {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                }
                let can_join = {
                    let st = lock_state(&state);
                    st.channel_permission(user_id, room_id, "join")
                };
                if !invite_valid && !can_join {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                }

                if !invite_valid && caller_role < ServerRole::Moderator {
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

                if !invite_valid && caller_role < ServerRole::Moderator && ch.meta.max_users > 0 {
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
                min_role,
                parent_id,
                permissions,
            } => {
                {
                    let st = lock_state(&state);
                    if st.role(user_id) < ServerRole::Administrator {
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
                if st.role(user_id) < ServerRole::Administrator || st.channels.len() >= MAX_CHANNELS {
                    continue;
                }
                if let Some(parent_id) = parent_id {
                    if !st.channels.contains_key(&parent_id) {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.target_ch_not_found"),
                        });
                        continue;
                    }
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
                            min_role,
                            parent_id,
                            permissions,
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
            ClientControlMsg::UpdateChannel {
                room_id,
                name,
                desc,
                password,
                max_users,
                min_role,
                parent_id,
            } => {
                let clean_name = sanitize_str(&name, MAX_CHANNEL_NAME_LEN).replace('\n', " ");
                let clean_desc = sanitize_str(&desc, MAX_CHANNEL_DESC_LEN).replace('\n', " ");
                if clean_name.is_empty() {
                    continue;
                }
                let pw_plain = password.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
                let pw_hash = match pw_plain {
                    Some(pw) => match tokio::task::spawn_blocking(move || net::hash_channel_password(&pw)).await {
                        Ok(Ok(h)) => Some(h),
                        _ => continue,
                    },
                    None => None,
                };
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_create_ch"),
                    });
                    continue;
                }
                if let Some(parent_id) = parent_id {
                    if parent_id == room_id || !st.channels.contains_key(&parent_id) {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.target_ch_not_found"),
                        });
                        continue;
                    }
                }
                let Some(channel) = st.channels.get_mut(&room_id) else {
                    continue;
                };
                channel.meta.name = clean_name.clone();
                channel.meta.desc = clean_desc;
                channel.meta.password_hash = pw_hash;
                channel.meta.max_users = max_users;
                channel.meta.min_role = min_role;
                channel.meta.parent_id = parent_id;
                st.save_channels();
                st.broadcast_state();
                st.broadcast_notice(format!("Channel updated: {clean_name}"));
            }
            ClientControlMsg::UpdateChannelPermissions { room_id, permissions } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator
                    || !st.channel_permission(user_id, room_id, "manage")
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_delete_ch"),
                    });
                    continue;
                }
                let Some(channel) = st.channels.get_mut(&room_id) else {
                    continue;
                };
                channel.meta.permissions = permissions;
                st.save_channels();
                st.broadcast_state();
                st.log(format!(
                    "[PERMISSIONS] #{user_id} {assigned_nick} updated channel #{room_id}"
                ));
            }
            ClientControlMsg::CreateChannelInvite { room_id, max_uses, expires_in_secs, role } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator
                    || !st.channels.contains_key(&room_id)
                {
                    continue;
                }
                let bytes = match net::random_bytes::<12>() {
                    Ok(bytes) => bytes,
                    Err(_) => continue,
                };
                let code = net::hex_encode(&bytes).to_uppercase();
                let expires_at_ms = if expires_in_secs == 0 {
                    None
                } else {
                    Some(now_ms().saturating_add(expires_in_secs as u64 * 1000))
                };
                let invite = ChannelInvite {
                    code: code.clone(),
                    room_id,
                    expires_at_ms,
                    max_uses: max_uses.clamp(1, 100),
                    uses: 0,
                    role,
                };
                st.invites.insert(code, invite.clone());
                let _ = ctrl_tx.try_send(ServerControlMsg::ChannelInviteCreated { invite });
                st.log(format!(
                    "[INVITE] #{user_id} {assigned_nick} created invite for channel #{room_id}"
                ));
            }
            ClientControlMsg::RevokeChannelInvite { code } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator {
                    continue;
                }
                st.invites.remove(code.trim());
                st.log(format!(
                    "[INVITE] #{user_id} {assigned_nick} revoked invite"
                ));
            }
            ClientControlMsg::DeleteChannel { room_id } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator {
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

                for child in st.channels.values_mut().filter(|c| c.meta.parent_id == Some(room_id)) {
                    child.meta.parent_id = None;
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
                if st.role(user_id) < ServerRole::Moderator {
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
                if st.role(user_id) < ServerRole::Administrator {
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
            ClientControlMsg::UnbanIdentity { identity_id } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator {
                    continue;
                }
                st.bans.identities.remove(&identity_id);
                st.timeouts.remove(&identity_id);
                st.warnings.remove(&identity_id);
                st.save_bans();
                st.log(format!(
                    "[ADMIN] identity {identity_id} unbanned by #{user_id} {assigned_nick}"
                ));
                st.broadcast_notice(format!("Unbanned identity {identity_id}"));
            }
            ClientControlMsg::WarnUser { target_user_id, reason } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Moderator {
                    continue;
                }
                let warning_target = st.clients.get(&target_user_id).map(|target| {
                    (target.identity_id.clone(), target.nick.clone(), target.ctrl_tx.clone())
                });
                let Some((target_key, target_nick, target_tx)) = warning_target else {
                    continue;
                };
                let count = st.warnings.entry(target_key).or_insert(0);
                *count = count.saturating_add(1);
                let clean_reason = sanitize_str(&reason, MAX_KICK_REASON_LEN).replace('\n', " ");
                let _ = target_tx.try_send(ServerControlMsg::Notice {
                    text: format!("Warning: {clean_reason}"),
                });
                st.log(format!(
                    "[WARN] #{target_user_id} {target_nick} by #{user_id} {assigned_nick}: {clean_reason}"
                ));
                st.broadcast_notice(format!(
                    "Warning for {target_nick}: {clean_reason}"
                ));
            }
            ClientControlMsg::TimeoutUser { target_user_id, duration_secs, reason } => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Moderator {
                    continue;
                }
                if target_user_id == user_id {
                    continue;
                }
                let duration_secs = duration_secs.clamp(30, 7 * 24 * 60 * 60);
                let timeout_target = st.clients.get(&target_user_id).map(|target| {
                    (
                        target.identity_id.clone(),
                        target.nick.clone(),
                        target.conn.clone(),
                        target.ctrl_tx.clone(),
                    )
                });
                let Some((target_key, target_nick, target_conn, target_tx)) = timeout_target else {
                    continue;
                };
                let until = now_ms().saturating_add(duration_secs as u64 * 1000);
                let clean_reason = sanitize_str(&reason, MAX_KICK_REASON_LEN).replace('\n', " ");
                st.timeouts.insert(target_key, until);
                let _ = target_tx.try_send(ServerControlMsg::Kicked {
                    reason: format!("Timed out for {duration_secs}s: {clean_reason}"),
                });
                st.log(format!(
                    "[TIMEOUT] #{target_user_id} {target_nick} for {duration_secs}s by #{user_id} {assigned_nick}: {clean_reason}"
                ));
                st.broadcast_notice(format!(
                    "{target_nick} timed out for {duration_secs}s"
                ));
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    target_conn.close(4u32.into(), b"timeout");
                });
            }
            ClientControlMsg::SetUserMuted { target_user_id, muted, reason } => {
                let mut st = lock_state(&state);
                let caller_room = st.clients.get(&user_id).map(|c| c.room_id);
                let allowed = caller_room
                    .map(|room| st.channel_permission(user_id, room, "mute"))
                    .unwrap_or(false);
                if st.role(user_id) < ServerRole::Moderator && !allowed {
                    continue;
                }
                if let Some(target) = st.clients.get_mut(&target_user_id) {
                    target.muted = muted;
                    target.send_or_drop(ServerControlMsg::ForcedStatus {
                        muted,
                        deafened: target.deafened,
                        reason: reason.clone(),
                    });
                    st.broadcast_state();
                }
            }
            ClientControlMsg::SetUserDeafened { target_user_id, deafened, reason } => {
                let mut st = lock_state(&state);
                let caller_room = st.clients.get(&user_id).map(|c| c.room_id);
                let allowed = caller_room
                    .map(|room| st.channel_permission(user_id, room, "mute"))
                    .unwrap_or(false);
                if st.role(user_id) < ServerRole::Moderator && !allowed {
                    continue;
                }
                if let Some(target) = st.clients.get_mut(&target_user_id) {
                    target.deafened = deafened;
                    target.send_or_drop(ServerControlMsg::ForcedStatus {
                        muted: target.muted,
                        deafened,
                        reason: reason.clone(),
                    });
                    st.broadcast_state();
                }
            }
            ClientControlMsg::MoveUser {
                target_user_id,
                room_id,
            } => {
                let mut st = lock_state(&state);
                let allowed = st.channel_permission(user_id, room_id, "move");
                if st.role(user_id) < ServerRole::Moderator && !allowed {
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
            ClientControlMsg::EditChat { message_id, text } => {
                let clean_text = sanitize_str(&text, MAX_CHAT_TEXT_LEN);
                if clean_text.is_empty() {
                    continue;
                }
                let mut st = lock_state(&state);
                let mut updated = None;
                let actor_role = st.role(user_id);
                if let Some(message) = st.server_history.iter_mut().find(|message| {
                    message.id == message_id
                        && (message.sender_id == user_id || actor_role >= ServerRole::Moderator)
                }) {
                    message.text = clean_text.clone();
                    message.edited = true;
                    updated = Some(message.clone());
                }
                if updated.is_none() {
                    for channel in st.channels.values_mut() {
                        if let Some(message) = channel.history.iter_mut().find(|message| {
                            message.id == message_id
                                && (message.sender_id == user_id || actor_role >= ServerRole::Moderator)
                        }) {
                            message.text = clean_text.clone();
                            message.edited = true;
                            updated = Some(message.clone());
                            break;
                        }
                    }
                }
                if let Some(chat) = updated {
                    st.broadcast_notice(format!("{} edited a message", assigned_nick));
                    let pkt = ServerControlMsg::ChatBroadcast(chat);
                    for client in st.clients.values() {
                        client.send_or_drop(pkt.clone());
                    }
                }
            }
            ClientControlMsg::DeleteChat { message_id } => {
                let mut st = lock_state(&state);
                let mut updated = None;
                let actor_role = st.role(user_id);
                if let Some(message) = st.server_history.iter_mut().find(|message| {
                    message.id == message_id
                        && (message.sender_id == user_id || actor_role >= ServerRole::Moderator)
                }) {
                    message.deleted = true;
                    message.text.clear();
                    message.image_data_url = None;
                    message.image_name = None;
                    updated = Some(message.clone());
                }
                if updated.is_none() {
                    for channel in st.channels.values_mut() {
                        if let Some(message) = channel.history.iter_mut().find(|message| {
                            message.id == message_id
                                && (message.sender_id == user_id || actor_role >= ServerRole::Moderator)
                        }) {
                            message.deleted = true;
                            message.text.clear();
                            message.image_data_url = None;
                            message.image_name = None;
                            updated = Some(message.clone());
                            break;
                        }
                    }
                }
                if let Some(chat) = updated {
                    let pkt = ServerControlMsg::ChatBroadcast(chat);
                    for client in st.clients.values() {
                        client.send_or_drop(pkt.clone());
                    }
                }
            }
            ClientControlMsg::ReactChat { message_id, emoji } => {
                let emoji = sanitize_str(&emoji, 16);
                if emoji.is_empty() {
                    continue;
                }
                let mut st = lock_state(&state);
                let mut updated = None;
                if let Some(message) = st.server_history.iter_mut().find(|message| message.id == message_id) {
                    apply_chat_reaction(message, user_id, &emoji);
                    updated = Some(message.clone());
                }
                if updated.is_none() {
                    for channel in st.channels.values_mut() {
                        if let Some(message) = channel.history.iter_mut().find(|message| message.id == message_id) {
                            apply_chat_reaction(message, user_id, &emoji);
                            updated = Some(message.clone());
                            break;
                        }
                    }
                }
                if let Some(chat) = updated {
                    let pkt = ServerControlMsg::ChatBroadcast(chat);
                    for client in st.clients.values() {
                        client.send_or_drop(pkt.clone());
                    }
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
                if scope == ChatScope::Channel && !st.channel_permission(user_id, sender_room, "chat") {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                }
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
                    edited: false,
                    deleted: false,
                    reactions: Vec::new(),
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
        let audit_path = opts.data_dir.join(ADMIN_AUDIT_FILE);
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
        let audit_logs = load_admin_audit(&audit_path);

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
            admin_token_path: token_path,
            admin_identities,
            bans,
            timeouts: HashMap::new(),
            warnings: HashMap::new(),
            invites: HashMap::new(),
            total_conns: 0,
            ip_conns: HashMap::new(),
            auth_failures: HashMap::new(),
            channels,
            clients: HashMap::new(),
            server_history: VecDeque::new(),
            logs: VecDeque::new(),
            audit_logs,
            channels_path,
            admins_path,
            bans_path,
            audit_path,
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
            admin_token: st.admin_token.clone(),
            channels,
            users,
            banned_ips,
            banned_identities,
            logs: st.logs.iter().cloned().collect(),
            audit_logs: st.audit_logs.iter().cloned().collect(),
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