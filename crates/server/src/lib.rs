use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub mod i18n;
mod sync;
#[cfg(test)]
mod tests;
pub mod update;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use bytes::Bytes;
use net::stats::ProcessMonitor;
use protocol::{
    AdminAuditEntry, ChannelInfo, ChannelPermissions, ChatMessage, ChatScope, ClientControlMsg,
    GroupPermission, PacketType, ServerControlMsg, ServerGroup, ServerRole, ServerStats, UserInfo,
    MAX_CHANNEL_DESC_LEN, MAX_CHANNEL_NAME_LEN, MAX_CHAT_TEXT_LEN, MAX_IMAGE_DIMENSION,
    MAX_IMAGE_PIXELS, MAX_IMAGE_RAW_BYTES, MAX_KICK_REASON_LEN, MAX_NICK_LEN, MAX_UDP_PACKET,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Notify};

const DEFAULT_ROOM_ID: u16 = 1;
const MAX_HISTORY: usize = 50;
const MAX_LOGS: usize = 200;
const MAX_CHANNELS: usize = 64;
const MAX_CLIENTS: usize = 500;
/// Leaves room for handshakes that are still authenticating.
const MAX_TOTAL_CONNS: usize = MAX_CLIENTS + 32;
const DEFAULT_MAX_CONNS_PER_IP: usize = 5;
/// Large enough for the join/leave notices of a burst on a full server.
const CLIENT_OUTBOUND_QUEUE: usize = 512;
const MAX_AUTH_FAILS_PER_MIN: u32 = 5;

const CHANNELS_FILE: &str = "channels.json";
const ADMINS_FILE: &str = "admins.json";
const GROUPS_FILE: &str = "groups.json";
const GUEST_GROUP_ID: &str = "guest";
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
    #[serde(default)]
    screen_share: protocol::ScreenShareSettings,
}

fn default_server_name() -> String {
    "SquadTalk Server".to_string()
}

fn default_max_clients() -> u32 {
    MAX_CLIENTS as u32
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
        screen_share: protocol::ScreenShareSettings::default(),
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
            bind_addr: "0.0.0.0:9988".parse().unwrap(),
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
    #[serde(default)]
    allowed_groups: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GroupData {
    groups: BTreeMap<String, ServerGroup>,
    assignments: HashMap<String, Vec<String>>,
}

impl Default for GroupData {
    fn default() -> Self {
        let guest = ServerGroup {
            id: GUEST_GROUP_ID.into(),
            name: "Guest".into(),
            permissions: vec![
                GroupPermission::Join,
                GroupPermission::Speak,
                GroupPermission::Chat,
                GroupPermission::SendImages,
                GroupPermission::Poke,
                GroupPermission::ReactChat,
                GroupPermission::EditOwnMessages,
                GroupPermission::DeleteOwnMessages,
            ],
        };
        Self {
            groups: BTreeMap::from([(guest.id.clone(), guest)]),
            assignments: HashMap::new(),
        }
    }
}

const ALL_GROUP_PERMISSIONS: &[GroupPermission] = &[
    GroupPermission::Join,
    GroupPermission::Speak,
    GroupPermission::Chat,
    GroupPermission::SendImages,
    GroupPermission::Poke,
    GroupPermission::ReactChat,
    GroupPermission::EditOwnMessages,
    GroupPermission::DeleteOwnMessages,
    GroupPermission::CreateChannel,
    GroupPermission::EditChannel,
    GroupPermission::DeleteChannel,
    GroupPermission::ManageChannelPermissions,
    GroupPermission::Mute,
    GroupPermission::Deafen,
    GroupPermission::Move,
    GroupPermission::Kick,
    GroupPermission::Ban,
    GroupPermission::Unban,
    GroupPermission::Warn,
    GroupPermission::Timeout,
    GroupPermission::EditOthersMessages,
    GroupPermission::DeleteOthersMessages,
    GroupPermission::ManageGroups,
];

impl GroupData {
    fn has_permission(
        &self,
        identity: &str,
        role: ServerRole,
        permission: GroupPermission,
    ) -> bool {
        if role >= ServerRole::Administrator {
            return true;
        }
        if role == ServerRole::Moderator
            && matches!(
                permission,
                GroupPermission::Join
                    | GroupPermission::Speak
                    | GroupPermission::Chat
                    | GroupPermission::SendImages
                    | GroupPermission::Poke
                    | GroupPermission::ReactChat
                    | GroupPermission::EditOwnMessages
                    | GroupPermission::DeleteOwnMessages
                    | GroupPermission::Mute
                    | GroupPermission::Deafen
                    | GroupPermission::Move
                    | GroupPermission::Kick
                    | GroupPermission::Warn
                    | GroupPermission::Timeout
                    | GroupPermission::EditOthersMessages
                    | GroupPermission::DeleteOthersMessages
            )
        {
            return true;
        }
        let assigned = self.assignments.get(identity);
        if let Some(ids) = assigned.filter(|ids| !ids.is_empty()) {
            ids.iter().any(|id| {
                self.groups
                    .get(id)
                    .is_some_and(|group| group.permissions.contains(&permission))
            })
        } else {
            role == ServerRole::User
                && self
                    .groups
                    .get(GUEST_GROUP_ID)
                    .is_some_and(|guest| guest.permissions.contains(&permission))
        }
    }

    fn groups_for(&self, identity: &str, role: ServerRole) -> Vec<String> {
        let assigned = self.assignments.get(identity).cloned().unwrap_or_default();
        if assigned.is_empty() && role == ServerRole::User {
            vec![GUEST_GROUP_ID.to_string()]
        } else {
            assigned
        }
    }

    fn permissions_for(&self, identity: &str, role: ServerRole) -> HashSet<GroupPermission> {
        let mut permissions = HashSet::new();
        if role >= ServerRole::Administrator {
            permissions.extend(ALL_GROUP_PERMISSIONS.iter().copied());
        } else if role == ServerRole::Moderator {
            permissions.extend([
                GroupPermission::Join,
                GroupPermission::Speak,
                GroupPermission::Chat,
                GroupPermission::SendImages,
                GroupPermission::Poke,
                GroupPermission::ReactChat,
                GroupPermission::EditOwnMessages,
                GroupPermission::DeleteOwnMessages,
                GroupPermission::Mute,
                GroupPermission::Deafen,
                GroupPermission::Move,
                GroupPermission::Kick,
                GroupPermission::Warn,
                GroupPermission::Timeout,
                GroupPermission::EditOthersMessages,
                GroupPermission::DeleteOthersMessages,
            ]);
        }
        for id in self.groups_for(identity, role) {
            if let Some(group) = self.groups.get(&id) {
                permissions.extend(group.permissions.iter().copied());
            }
        }
        permissions
    }
}

fn load_groups(path: &Path) -> anyhow::Result<GroupData> {
    let data = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<GroupData>(&bytes)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => GroupData::default(),
        Err(err) => return Err(err.into()),
    };
    anyhow::ensure!(
        data.groups.contains_key(GUEST_GROUP_ID),
        "Guest group is missing"
    );
    for (id, group) in &data.groups {
        anyhow::ensure!(*id == group.id, "Group ID does not match its key");
    }
    for groups in data.assignments.values() {
        anyhow::ensure!(
            groups
                .iter()
                .all(|id| id != GUEST_GROUP_ID && data.groups.contains_key(id)),
            "Group assignment references an invalid group"
        );
    }
    Ok(data)
}

fn save_group_data(path: &Path, data: &GroupData) -> anyhow::Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(data)?)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let suffix = net::hex_encode(&net::random_bytes::<8>()?);
    let temp = path.with_extension(format!("json.{suffix}.tmp"));
    let result = (|| -> anyhow::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() && temp.exists() {
        if let Err(error) = std::fs::remove_file(&temp) {
            eprintln!("Failed to remove {}: {error}", temp.display());
        }
    }
    result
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
            allowed_groups: self.meta.allowed_groups.clone(),
        }
    }
}

struct ScreenVideoMailbox {
    frames: Mutex<VecDeque<Arc<Vec<u8>>>>,
    notify: Notify,
}

impl ScreenVideoMailbox {
    fn new() -> Self {
        Self {
            frames: Mutex::new(VecDeque::with_capacity(6)),
            notify: Notify::new(),
        }
    }

    fn push(&self, packet: Arc<Vec<u8>>) {
        let is_delta = packet.get(25).copied() == Some(protocol::SCREEN_CODEC_H264_DELTA);
        let mut guard = self.frames.lock().unwrap_or_else(|e| e.into_inner());
        if !is_delta {
            // Keyframe or intra-frame supersedes any older unread frames.
            guard.clear();
            guard.push_back(packet);
        } else if guard.len() < 6 {
            guard.push_back(packet);
        }
        drop(guard);
        self.notify.notify_one();
    }

    fn take(&self) -> Option<Arc<Vec<u8>>> {
        self.frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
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
    screen_sharing: Option<u64>,
    conn: quinn::Connection,
    ctrl_tx: mpsc::Sender<ServerControlMsg>,
    screen_video_slot: Arc<ScreenVideoMailbox>,
    supports_delta: bool,
    view: sync::SentView,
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
            screen_sharing: self.screen_sharing.is_some(),
            role: self.role,
            groups: Vec::new(),
            effective_permissions: Vec::new(),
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

#[derive(Default)]
struct VoiceCounters {
    in_packets: AtomicU64,
    in_bytes: AtomicU64,
    out_packets: AtomicU64,
    out_bytes: AtomicU64,
    rate_limited: AtomicU64,
    send_errors: AtomicU64,
}

impl VoiceCounters {
    fn add(counter: &AtomicU64, value: u64) {
        counter.fetch_add(value, Ordering::Relaxed);
    }
}

struct ServerState {
    voice: Arc<VoiceCounters>,
    monitor: ProcessMonitor,
    started_at: Instant,
    running: bool,
    print_stdout: bool,
    tr: Arc<i18n::Translator>,
    next_user_id: u32,
    next_msg_id: u64,
    next_log_seq: u64,
    server_name: String,
    server_info: String,
    max_clients: u32,
    screen_share: protocol::ScreenShareSettings,
    server_password: String,
    server_info_path: PathBuf,
    admin_token: String,
    admin_token_path: PathBuf,
    admin_identities: HashMap<String, ServerRole>,
    groups: GroupData,
    groups_path: PathBuf,
    bans: BanList,
    timeouts: HashMap<String, u64>,
    warnings: HashMap<String, u32>,
    total_conns: usize,
    ip_conns: HashMap<IpAddr, usize>,
    auth_failures: HashMap<IpAddr, (u32, Instant)>,
    channels: BTreeMap<u16, ChannelRecord>,
    clients: HashMap<u32, ClientHandle>,
    published: sync::Published,
    state_changed: Arc<Notify>,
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
    fn audit(&mut self, actor_user_id: u32, actor_nick: &str, action: &str, target: &str) {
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
        if let Ok(json) =
            serde_json::to_string_pretty(&self.audit_logs.iter().cloned().collect::<Vec<_>>())
        {
            let _ = std::fs::write(&self.audit_path, json);
        }
    }
    fn has_permission(&self, user_id: u32, permission: GroupPermission) -> bool {
        self.clients.get(&user_id).is_some_and(|client| {
            self.groups
                .has_permission(&client.identity_id, client.role, permission)
        })
    }

    fn can_access_channel(&self, client: &ClientHandle, room_id: u16) -> bool {
        self.channels.get(&room_id).is_some_and(|channel| {
            client.role >= channel.meta.min_role
                || self
                    .groups
                    .groups_for(&client.identity_id, client.role)
                    .iter()
                    .any(|id| channel.meta.allowed_groups.contains(id))
        })
    }

    fn channel_permission(&self, user_id: u32, room_id: u16, permission: &str) -> bool {
        let Some(client) = self.clients.get(&user_id) else {
            return false;
        };
        let Some(channel) = self.channels.get(&room_id) else {
            return false;
        };
        if !self.can_access_channel(client, room_id) {
            return false;
        }
        let role = client.role;
        match permission {
            "join" => {
                self.has_permission(user_id, GroupPermission::Join)
                    && (role >= ServerRole::Administrator || channel.meta.permissions.can_join)
            }
            "speak" => {
                self.has_permission(user_id, GroupPermission::Speak)
                    && channel.meta.permissions.can_speak
            }
            "chat" => {
                self.has_permission(user_id, GroupPermission::Chat)
                    && (role >= ServerRole::Administrator || channel.meta.permissions.can_chat)
            }
            "mute" => self.has_permission(user_id, GroupPermission::Mute),
            "move" => self.has_permission(user_id, GroupPermission::Move),
            "manage" => self.has_permission(user_id, GroupPermission::ManageChannelPermissions),
            _ => false,
        }
    }

    fn identity_role(&self, identity: &str) -> ServerRole {
        let stored = self
            .admin_identities
            .get(identity)
            .copied()
            .unwrap_or(ServerRole::User);
        self.clients
            .values()
            .filter(|client| client.identity_id == identity)
            .map(|client| client.role)
            .max()
            .unwrap_or(stored)
            .max(stored)
    }

    fn can_change_groups(
        &self,
        actor_id: u32,
        updated: &GroupData,
        changed_group: Option<&str>,
        target: Option<&str>,
    ) -> bool {
        let Some(actor) = self.clients.get(&actor_id) else {
            return false;
        };
        if actor.role == ServerRole::Owner {
            return true;
        }
        let actor_permissions = self.groups.permissions_for(&actor.identity_id, actor.role);
        if !actor_permissions.contains(&GroupPermission::ManageGroups) {
            return false;
        }
        if let Some(id) = changed_group {
            for data in [&self.groups, updated] {
                if let Some(group) = data.groups.get(id) {
                    let permissions: HashSet<_> = group.permissions.iter().copied().collect();
                    if !permissions.is_subset(&actor_permissions)
                        || permissions == actor_permissions
                    {
                        return false;
                    }
                }
            }
        }
        let mut identities: HashSet<String> = self.groups.assignments.keys().cloned().collect();
        identities.extend(updated.assignments.keys().cloned());
        identities.extend(
            self.clients
                .values()
                .map(|client| client.identity_id.clone()),
        );
        if let Some(identity) = target {
            identities.insert(identity.to_string());
        }
        for identity in identities {
            let role = self.identity_role(&identity);
            let before = self.groups.permissions_for(&identity, role);
            let after = updated.permissions_for(&identity, role);
            if before != after || target == Some(identity.as_str()) {
                if identity == actor.identity_id
                    || role == ServerRole::Owner
                    || !before.is_subset(&actor_permissions)
                    || before == actor_permissions
                    || !after.is_subset(&actor_permissions)
                    || after == actor_permissions
                {
                    return false;
                }
            }
        }
        true
    }

    fn enforce_channel_access(&mut self) {
        let displaced: Vec<u32> = self
            .clients
            .values()
            .filter(|client| {
                !self.can_access_channel(client, client.room_id)
                    || (client.room_id != DEFAULT_ROOM_ID
                        && !self.channel_permission(client.user_id, client.room_id, "join"))
            })
            .map(|client| client.user_id)
            .collect();
        if displaced.is_empty() {
            return;
        }
        let history: Vec<ChatMessage> = self
            .channels
            .get(&DEFAULT_ROOM_ID)
            .map(|channel| channel.history.iter().cloned().collect())
            .unwrap_or_default();
        for id in displaced {
            let can_enter_lobby = self
                .clients
                .get(&id)
                .is_some_and(|client| self.can_access_channel(client, DEFAULT_ROOM_ID));
            if can_enter_lobby {
                if let Some(client) = self.clients.get_mut(&id) {
                    client.room_id = DEFAULT_ROOM_ID;
                    client.send_or_drop(ServerControlMsg::JoinedRoom {
                        room_id: DEFAULT_ROOM_ID,
                        history: history.clone(),
                    });
                    client.send_or_drop(ServerControlMsg::Notice {
                        text: self.tr.t("notice.access_revoked"),
                    });
                }
            } else if let Some(client) = self.clients.remove(&id) {
                self.log(format!(
                    "[ACCESS] Disconnected #{id}: no access to the default channel"
                ));
                client
                    .conn
                    .close(5u32.into(), b"default channel access denied");
            }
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

    /// `max_clients` from `server_info.json`, where 0 means the hard limit.
    fn client_limit(&self) -> usize {
        match self.max_clients as usize {
            0 => MAX_CLIENTS,
            limit => limit.min(MAX_CLIENTS),
        }
    }

    fn stats(&mut self) -> ServerStats {
        let usage = self.monitor.sample();
        let rtts: Vec<u64> = self
            .clients
            .values()
            .map(|c| c.conn.rtt().as_millis() as u64)
            .collect();
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        ServerStats {
            uptime_ms: self.started_at.elapsed().as_millis() as u64,
            cpu_pct: usage.cpu_pct,
            memory_bytes: usage.memory_bytes,
            clients: self.clients.len() as u32,
            channels: self.channels.len() as u32,
            voice_in_packets: read(&self.voice.in_packets),
            voice_in_bytes: read(&self.voice.in_bytes),
            voice_out_packets: read(&self.voice.out_packets),
            voice_out_bytes: read(&self.voice.out_bytes),
            voice_rate_limited: read(&self.voice.rate_limited),
            voice_send_errors: read(&self.voice.send_errors),
            avg_rtt_ms: (rtts.iter().sum::<u64>() / rtts.len().max(1) as u64) as u32,
            max_rtt_ms: rtts.iter().copied().max().unwrap_or(0) as u32,
        }
    }

    fn role(&self, user_id: u32) -> ServerRole {
        self.clients
            .get(&user_id)
            .map(|c| c.role)
            .unwrap_or(ServerRole::User)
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

    fn can_view_channel_members(&self, viewer: &ClientHandle, room_id: u16) -> bool {
        self.can_access_channel(viewer, room_id)
    }

    /// Schedules an update; see [`sync`].
    fn broadcast_state(&self) {
        self.state_changed.notify_one();
    }

    fn broadcast_channel_move(&self, room_id: u16, target_user_id: u32, text: String) {
        let msg = ServerControlMsg::Notice { text };
        for client in self.clients.values() {
            if client.user_id == target_user_id || self.can_view_channel_members(client, room_id) {
                client.send_or_drop(msg.clone());
            }
        }
    }

    fn chat_for_viewer(&self, viewer: &ClientHandle, chat: &ChatMessage) -> ChatMessage {
        let mut visible = chat.clone();
        if chat.scope == ChatScope::Server && !self.can_view_channel_members(viewer, chat.room_id) {
            visible.room_id = 0;
        }
        visible
    }

    fn broadcast_chat(&self, chat: &ChatMessage) {
        for viewer in self.clients.values() {
            if chat.scope == ChatScope::Server || viewer.room_id == chat.room_id {
                viewer.send_or_drop(ServerControlMsg::ChatBroadcast(
                    self.chat_for_viewer(viewer, chat),
                ));
            }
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
            allowed_groups: Vec::new(),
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
            allowed_groups: Vec::new(),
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
            allowed_groups: Vec::new(),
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
            allowed_groups: Vec::new(),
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
            allowed_groups: Vec::new(),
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
            supports_delta,
            initial_room_id,
            initial_room_name,
            initial_room_password,
        })) => (
            nick,
            public_key_hex,
            signature_hex,
            muted,
            deafened,
            password,
            supports_delta,
            initial_room_id,
            initial_room_name,
            initial_room_password,
        ),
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
        if st.clients.len() >= st.client_limit() {
            conn.close(4u32.into(), b"server full");
            return;
        }
    }

    let identity_id = match net::verify_challenge_signature(&hello.1, &challenge, &hello.2) {
        Ok(id) => id,
        Err(_) => {
            lock_state(&state)
                .log(tr.tf("log.auth_invalid_sig", &[("remote", &remote.to_string())]));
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
        let timed_out = st
            .timeouts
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

    let screen_video_slot = Arc::new(ScreenVideoMailbox::new());
    let video_writer_conn = conn.clone();
    let video_writer_slot = Arc::clone(&screen_video_slot);
    let video_writer_task = tokio::spawn(async move {
        loop {
            video_writer_slot.notify.notified().await;
            while let Some(packet) = video_writer_slot.take() {
                let Ok(mut uni) = video_writer_conn.open_uni().await else {
                    return;
                };
                let write_res = tokio::time::timeout(Duration::from_secs(3), async {
                    uni.write_all(&packet).await?;
                    uni.finish()?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
                if write_res.is_err() && video_writer_conn.close_reason().is_some() {
                    return;
                }
            }
        }
    });

    let setup = (|| {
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
                screen_sharing: None,
                conn: conn.clone(),
                ctrl_tx: ctrl_tx.clone(),
                screen_video_slot: Arc::clone(&screen_video_slot),
                supports_delta: hello.6,
                view: sync::SentView::default(),
            },
        );

        let initial_room = hello
            .7
            .and_then(|room_id| st.channels.contains_key(&room_id).then_some(room_id))
            .or_else(|| {
                let name = hello
                    .8
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())?;
                st.channels
                    .iter()
                    .find_map(|(room_id, channel)| (channel.meta.name == name).then_some(*room_id))
            });

        if let Some(room_id) = initial_room {
            let allowed = st.channel_permission(uid, room_id, "join");
            let password_ok = role >= ServerRole::Moderator
                || st
                    .channels
                    .get(&room_id)
                    .and_then(|channel| channel.meta.password_hash.as_deref())
                    .map(|hash| {
                        net::verify_channel_password(
                            room_id,
                            hello.9.as_deref().unwrap_or("").trim(),
                            hash,
                        )
                    })
                    .unwrap_or(true);
            let not_full = role >= ServerRole::Moderator
                || st.channels.get(&room_id).is_none_or(|channel| {
                    channel.meta.max_users == 0
                        || st
                            .clients
                            .values()
                            .filter(|client| client.room_id == room_id)
                            .count()
                            < channel.meta.max_users as usize
                });

            if allowed && password_ok && not_full {
                if let Some(client) = st.clients.get_mut(&uid) {
                    client.room_id = room_id;
                }
            }
        }

        let viewer = st.clients.get(&uid).expect("new client is present");
        if !st.can_access_channel(viewer, DEFAULT_ROOM_ID) {
            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                message: tr.t("err.default_channel_denied"),
            });
            st.clients.remove(&uid);
            return None;
        }
        let (channels, users, groups) = st.first_view(uid);
        let viewer = st.clients.get(&uid).expect("new client is present");
        let server_history: Vec<ChatMessage> = st
            .server_history
            .iter()
            .map(|chat| st.chat_for_viewer(viewer, chat))
            .collect();
        let welcome_room_id = st
            .clients
            .get(&uid)
            .map(|client| client.room_id)
            .unwrap_or(DEFAULT_ROOM_ID);
        let channel_history: Vec<ChatMessage> = st
            .channels
            .get(&welcome_room_id)
            .map(|c| c.history.iter().cloned().collect())
            .unwrap_or_default();

        let welcome = ServerControlMsg::Welcome {
            user_id: uid,
            identity_id: identity_id.clone(),
            nick: clean_nick.clone(),
            server_name: st.server_name.clone(),
            server_info: st.server_info.clone(),
            max_clients: st.client_limit() as u32,
            supports_stats: true,
            screen_share: st.screen_share,
            room_id: welcome_room_id,
            channels,
            users,
            groups,
            server_history,
            channel_history,
        };
        let _ = ctrl_tx.try_send(welcome);
        st.broadcast_state();
        st.broadcast_notice(tr.tf("notice.joined", &[("nick", &clean_nick)]));
        st.log(format!("[+] #{uid} {clean_nick}"));
        Some((uid, clean_nick))
    })();
    let Some((user_id, assigned_nick)) = setup else {
        video_writer_task.abort();
        drop(ctrl_tx);
        let _ = writer_task.await;
        tokio::time::sleep(Duration::from_millis(80)).await;
        conn.close(5u32.into(), b"default channel access denied");
        return;
    };

    let dgram_conn = conn.clone();
    let dgram_state = Arc::clone(&state);
    let dgram_tr = Arc::clone(&tr);
    let dgram_task = tokio::spawn(async move {
        let mut out = [0u8; MAX_UDP_PACKET];
        let mut voice_rl = RateWindow::new(75, Duration::from_secs(1));
        let mut screen_audio_rl = RateWindow::new(75, Duration::from_secs(1));
        let voice = Arc::clone(&lock_state(&dgram_state).voice);
        while let Ok(data) = dgram_conn.read_datagram().await {
            let Ok((mut header, payload)) = protocol::decode(&data) else {
                continue;
            };
            match header.packet_type {
                PacketType::Voice => {
                    VoiceCounters::add(&voice.in_packets, 1);
                    VoiceCounters::add(&voice.in_bytes, data.len() as u64);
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
                        VoiceCounters::add(&voice.rate_limited, 1);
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
                        if target.send_datagram(pkt.clone()).is_ok() {
                            VoiceCounters::add(&voice.out_packets, 1);
                            VoiceCounters::add(&voice.out_bytes, pkt.len() as u64);
                        } else {
                            VoiceCounters::add(&voice.send_errors, 1);
                        }
                    }
                }
                PacketType::ScreenAudio => {
                    let count = screen_audio_rl.check();
                    if count > 300 {
                        continue;
                    }
                    if count > 75 {
                        continue;
                    }
                    let (room_id, targets): (u16, Vec<quinn::Connection>) = {
                        let st = lock_state(&dgram_state);
                        if !st.screen_share.enabled {
                            continue;
                        }
                        let Some(me) = st.clients.get(&user_id) else {
                            break;
                        };
                        let room = me.room_id;
                        let peers = st
                            .clients
                            .values()
                            .filter(|c| c.user_id != user_id && c.room_id == room)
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
            }
        }
    });

    let uni_conn = conn.clone();
    let uni_state = Arc::clone(&state);
    let uni_task = tokio::spawn(async move {
        let mut bw_window_start = Instant::now();
        let mut bw_bytes: u64 = 0;
        let mut fps_window_start = Instant::now();
        let mut fps_count: u32 = 0;
        while let Ok(mut uni) = uni_conn.accept_uni().await {
            let mut hdr_buf = [0u8; protocol::SCREEN_FRAME_HEADER_LEN];
            if tokio::time::timeout(Duration::from_secs(5), uni.read_exact(&mut hdr_buf))
                .await
                .is_err()
            {
                continue;
            }
            let Some(mut hdr) = protocol::ScreenFrameHeader::decode(&hdr_buf) else {
                continue;
            };
            let payload_len = hdr.payload_len as usize;
            let mut packet = vec![0u8; protocol::SCREEN_FRAME_HEADER_LEN + payload_len];
            if tokio::time::timeout(
                Duration::from_secs(5),
                uni.read_exact(&mut packet[protocol::SCREEN_FRAME_HEADER_LEN..]),
            )
            .await
            .is_err()
            {
                continue;
            }

            let now = Instant::now();
            if now.duration_since(bw_window_start) >= Duration::from_secs(1) {
                bw_window_start = now;
                bw_bytes = 0;
            }
            if now.duration_since(fps_window_start) >= Duration::from_secs(1) {
                fps_window_start = now;
                fps_count = 0;
            }

            let recipients: Vec<Arc<ScreenVideoMailbox>> = {
                let st = lock_state(&uni_state);
                if !st.screen_share.enabled {
                    continue;
                }
                if (hdr.width as u32) > st.screen_share.max_width
                    || (hdr.height as u32) > st.screen_share.max_height
                {
                    continue;
                }
                fps_count = fps_count.saturating_add(1);
                if fps_count > st.screen_share.max_fps.saturating_add(2) {
                    continue;
                }
                let is_key = hdr.codec != protocol::SCREEN_CODEC_H264_DELTA;
                let budget_bytes =
                    ((st.screen_share.max_bandwidth_mbps as u64) * 125_000).saturating_add(512_000);
                let burst_limit = budget_bytes.saturating_add((payload_len as u64) * 2);
                if !is_key && bw_bytes.saturating_add(payload_len as u64) > burst_limit {
                    continue;
                }
                bw_bytes = bw_bytes.saturating_add(payload_len as u64);

                let Some(me) = st.clients.get(&user_id) else {
                    break;
                };
                let room = me.room_id;
                st.clients
                    .values()
                    .filter(|c| c.user_id != user_id && c.room_id == room)
                    .map(|c| Arc::clone(&c.screen_video_slot))
                    .collect()
            };

            if recipients.is_empty() {
                continue;
            }
            hdr.sender_id = user_id;
            let mut stamped_hdr = [0u8; protocol::SCREEN_FRAME_HEADER_LEN];
            hdr.encode(&mut stamped_hdr);
            packet[..protocol::SCREEN_FRAME_HEADER_LEN].copy_from_slice(&stamped_hdr);
            let shared = Arc::new(packet);
            for slot in recipients {
                slot.push(Arc::clone(&shared));
            }
        }
    });

    let mut ctrl_rl = RateWindow::new(25, Duration::from_secs(5));
    let mut chat_rl = RateWindow::new(5, Duration::from_secs(5));
    let mut img_rl = RateWindow::new(2, Duration::from_secs(15));
    let uid_str = user_id.to_string();

    while let Ok(msg) = net::recv_control::<ClientControlMsg>(&mut recv).await {
        let is_screen_frame = matches!(
            msg,
            ClientControlMsg::SendScreenFrame { .. }
                | ClientControlMsg::SendScreenAudioFrame { .. }
        );
        if !is_screen_frame && !ctrl_rl.allow() {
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
                    if st.admin_identities.get(&identity_id) != Some(&ServerRole::Owner) {
                        let mut updated_admins = st.admin_identities.clone();
                        updated_admins.insert(identity_id.clone(), ServerRole::Owner);
                        let result = (|| -> anyhow::Result<()> {
                            let json = serde_json::to_string_pretty(&updated_admins)?;
                            std::fs::write(&st.admins_path, json)?;
                            Ok(())
                        })();
                        if let Err(err) = result {
                            eprintln!("Failed to save {}: {err}", st.admins_path.display());
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t("err.owner_save_failed"),
                            });
                            continue;
                        }
                        st.admin_identities = updated_admins;
                    }
                    let mut newly_granted = false;
                    for c in st
                        .clients
                        .values_mut()
                        .filter(|c| c.identity_id == identity_id)
                    {
                        newly_granted |= c.role != ServerRole::Owner;
                        c.role = ServerRole::Owner;
                        c.is_admin = true;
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
            ClientControlMsg::UpdateServerSettings {
                name,
                max_clients,
                screen_share,
            } => {
                let clean_name = sanitize_str(&name, 64).replace('\n', " ");
                if clean_name.is_empty() {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
                    continue;
                }

                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
                    continue;
                }
                let max_clients = max_clients.clamp(1, MAX_CLIENTS as u32);
                let screen_share = screen_share.unwrap_or(st.screen_share).sanitized();
                let metadata = ServerMetaFile {
                    name: clean_name.clone(),
                    info: st.server_info.clone(),
                    max_clients,
                    password: st.server_password.clone(),
                    screen_share,
                };
                let encoded = match serde_json::to_vec_pretty(&metadata) {
                    Ok(encoded) => encoded,
                    Err(error) => {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: format!("Failed to encode server settings: {error}"),
                        });
                        continue;
                    }
                };
                if let Err(error) = write_atomic(&st.server_info_path, &encoded) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: format!("Failed to save server settings: {error}"),
                    });
                    continue;
                }
                st.server_name = clean_name;
                st.max_clients = max_clients;
                st.screen_share = screen_share;
                st.publish_server_settings();
                st.audit(
                    user_id,
                    &assigned_nick,
                    "UPDATE_SERVER_SETTINGS",
                    &max_clients.to_string(),
                );
                st.broadcast_notice(tr.t("notice.server_settings_updated"));
            }
            ClientControlMsg::RotateAdminToken => {
                let mut st = lock_state(&state);
                if st.role(user_id) != ServerRole::Owner {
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
                st.audit(user_id, &assigned_nick, "ROTATE_ADMIN_TOKEN", "server");
                st.log(format!(
                    "[SECURITY] owner #{user_id} {assigned_nick} rotated the admin token"
                ));
                let _ = ctrl_tx.try_send(ServerControlMsg::Notice {
                    text: format!("New admin token: {new_token}"),
                });
            }
            ClientControlMsg::GetServerStats => {
                let mut st = lock_state(&state);
                if st.role(user_id) < ServerRole::Administrator {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_role"),
                    });
                    continue;
                }
                let stats = st.stats();
                let _ = ctrl_tx.try_send(ServerControlMsg::ServerStats { stats });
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
                if !is_owner {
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
                            st.audit(user_id, &assigned_nick, "CONFIRM_ADMIN", &clean_operation);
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
                if st.role(user_id) != ServerRole::Owner {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_role"),
                    });
                    continue;
                }
                let Some(target) = st.clients.get(&target_user_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                    continue;
                };
                let target_key = target.identity_id.clone();
                let target_nick = target.nick.clone();
                if target_key == identity_id {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_role"),
                    });
                    continue;
                }
                let mut updated_admins = st.admin_identities.clone();
                if role == ServerRole::User {
                    updated_admins.remove(&target_key);
                } else {
                    updated_admins.insert(target_key.clone(), role);
                }
                let result = (|| -> anyhow::Result<()> {
                    write_atomic(
                        &st.admins_path,
                        &serde_json::to_vec_pretty(&updated_admins)?,
                    )
                })();
                if let Err(error) = result {
                    eprintln!("Failed to save roles: {error}");
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.role_save"),
                    });
                    continue;
                }
                st.admin_identities = updated_admins;
                for target in st
                    .clients
                    .values_mut()
                    .filter(|c| c.identity_id == target_key)
                {
                    target.role = role;
                    target.is_admin = role >= ServerRole::Moderator;
                }
                st.enforce_channel_access();
                st.audit(
                    user_id,
                    &assigned_nick,
                    "SET_USER_ROLE",
                    &format!("{target_nick}:#{target_user_id}:{role:?}"),
                );
                st.broadcast_state();
                st.broadcast_notice(format!("{}: {}", tr.t("notice.role_changed"), target_nick));
            }
            ClientControlMsg::SaveGroup { mut group } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::ManageGroups) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
                    continue;
                }
                group.name = sanitize_str(&group.name, 32).replace('\n', " ");
                if group.name.is_empty() || group.permissions.len() > ALL_GROUP_PERMISSIONS.len() {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_invalid"),
                    });
                    continue;
                }
                group.permissions.sort();
                group.permissions.dedup();
                if group.id.is_empty() {
                    if st.groups.groups.len() >= 64 {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.group_limit"),
                        });
                        continue;
                    }
                    let bytes = match net::random_bytes::<16>() {
                        Ok(bytes) => bytes,
                        Err(error) => {
                            eprintln!("Failed to create group ID: {error}");
                            let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                message: tr.t("err.group_save"),
                            });
                            continue;
                        }
                    };
                    group.id = net::hex_encode(&bytes);
                    if st.groups.groups.contains_key(&group.id) {
                        let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                            message: tr.t("err.group_save"),
                        });
                        continue;
                    }
                } else if !st.groups.groups.contains_key(&group.id) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_invalid"),
                    });
                    continue;
                }
                let mut updated = st.groups.clone();
                updated.groups.insert(group.id.clone(), group.clone());
                if !st.can_change_groups(user_id, &updated, Some(&group.id), None) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_delegate"),
                    });
                    continue;
                }
                if let Err(error) = save_group_data(&st.groups_path, &updated) {
                    eprintln!("Failed to save groups: {error}");
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_save"),
                    });
                    continue;
                }
                st.groups = updated;
                st.enforce_channel_access();
                st.audit(user_id, &assigned_nick, "SAVE_GROUP", &group.id);
                st.broadcast_state();
            }
            ClientControlMsg::DeleteGroup { group_id } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::ManageGroups)
                    || group_id == GUEST_GROUP_ID
                    || !st.groups.groups.contains_key(&group_id)
                    || st
                        .groups
                        .assignments
                        .values()
                        .any(|ids| ids.contains(&group_id))
                    || st
                        .channels
                        .values()
                        .any(|channel| channel.meta.allowed_groups.contains(&group_id))
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_delete"),
                    });
                    continue;
                }
                let mut updated = st.groups.clone();
                updated.groups.remove(&group_id);
                if !st.can_change_groups(user_id, &updated, Some(&group_id), None) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_delegate"),
                    });
                    continue;
                }
                if let Err(error) = save_group_data(&st.groups_path, &updated) {
                    eprintln!("Failed to save groups: {error}");
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_save"),
                    });
                    continue;
                }
                st.groups = updated;
                st.enforce_channel_access();
                st.audit(user_id, &assigned_nick, "DELETE_GROUP", &group_id);
                st.broadcast_state();
            }
            ClientControlMsg::SetUserGroups {
                target_user_id,
                mut group_ids,
            } => {
                let mut st = lock_state(&state);
                let Some(target) = st.clients.get(&target_user_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.user_not_found"),
                    });
                    continue;
                };
                let identity = target.identity_id.clone();
                group_ids.sort();
                group_ids.dedup();
                if !st.has_permission(user_id, GroupPermission::ManageGroups)
                    || group_ids.len() > 16
                    || group_ids
                        .iter()
                        .any(|id| id == GUEST_GROUP_ID || !st.groups.groups.contains_key(id))
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_invalid"),
                    });
                    continue;
                }
                let mut updated = st.groups.clone();
                if group_ids.is_empty() {
                    updated.assignments.remove(&identity);
                } else {
                    updated.assignments.insert(identity.clone(), group_ids);
                }
                if !st.can_change_groups(user_id, &updated, None, Some(&identity)) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_delegate"),
                    });
                    continue;
                }
                if let Err(error) = save_group_data(&st.groups_path, &updated) {
                    eprintln!("Failed to save groups: {error}");
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_save"),
                    });
                    continue;
                }
                st.groups = updated;
                st.enforce_channel_access();
                st.audit(user_id, &assigned_nick, "SET_USER_GROUPS", &identity);
                st.broadcast_state();
            }
            ClientControlMsg::SetChannelGroups {
                room_id,
                mut group_ids,
            } => {
                let mut st = lock_state(&state);
                group_ids.sort();
                group_ids.dedup();
                if !st.has_permission(user_id, GroupPermission::ManageChannelPermissions)
                    || !st.channels.contains_key(&room_id)
                    || group_ids
                        .iter()
                        .any(|id| !st.groups.groups.contains_key(id))
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_invalid"),
                    });
                    continue;
                }
                let mut channels: Vec<_> = st
                    .channels
                    .values()
                    .map(|channel| channel.meta.clone())
                    .collect();
                if let Some(channel) = channels.iter_mut().find(|channel| channel.id == room_id) {
                    channel.allowed_groups = group_ids.clone();
                }
                let result = (|| -> anyhow::Result<()> {
                    write_atomic(&st.channels_path, &serde_json::to_vec_pretty(&channels)?)
                })();
                if let Err(error) = result {
                    eprintln!("Failed to save channel groups: {error}");
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.group_save"),
                    });
                    continue;
                }
                if let Some(channel) = st.channels.get_mut(&room_id) {
                    channel.meta.allowed_groups = group_ids;
                }
                st.enforce_channel_access();
                st.audit(
                    user_id,
                    &assigned_nick,
                    "SET_CHANNEL_GROUPS",
                    &room_id.to_string(),
                );
                st.broadcast_state();
            }
            ClientControlMsg::SwitchRoom {
                room_id,
                password,
                invite_code,
            } => {
                if invite_code
                    .as_deref()
                    .is_some_and(|code| !code.trim().is_empty())
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_invites_removed"),
                    });
                    continue;
                }
                let (caller_role, stored_hash, auth_locked) = {
                    let mut st = lock_state(&state);
                    let locked = st.is_auth_locked(remote_ip);
                    let role = st.role(user_id);
                    let hash = st
                        .channels
                        .get(&room_id)
                        .and_then(|c| c.meta.password_hash.clone());
                    (role, hash, locked)
                };

                let can_join = {
                    let st = lock_state(&state);
                    st.channel_permission(user_id, room_id, "join")
                };
                if !can_join {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                }

                if caller_role < ServerRole::Moderator {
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
                if st.role(user_id) != caller_role
                    || !st.channel_permission(user_id, room_id, "join")
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                }
                let Some(ch) = st.channels.get(&room_id) else {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.channel_not_found"),
                    });
                    continue;
                };

                if caller_role < ServerRole::Moderator && ch.meta.max_users > 0 {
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
                let mut old_share: Option<(u64, u16)> = None;
                let moved = if let Some(client) = st.clients.get_mut(&user_id) {
                    if client.room_id != room_id {
                        let prev_room = client.room_id;
                        if let Some(share_id) = client.screen_sharing.take() {
                            old_share = Some((share_id, prev_room));
                        }
                        client.room_id = room_id;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };

                if let Some((share_id, prev_room)) = old_share {
                    for peer in st.clients.values_mut() {
                        if peer.user_id != user_id && peer.room_id == prev_room {
                            peer.send_or_drop(ServerControlMsg::ScreenShareStopped {
                                share_id,
                                sender_id: user_id,
                                room_id: prev_room,
                            });
                        }
                    }
                }

                if moved {
                    st.log(format!(
                        "[->] #{user_id} {assigned_nick} => #{room_id} {ch_name}"
                    ));
                    let _ = ctrl_tx.try_send(ServerControlMsg::JoinedRoom { room_id, history });
                    st.broadcast_state();
                    st.broadcast_channel_move(
                        room_id,
                        user_id,
                        tr.tf(
                            "notice.moved_self",
                            &[("nick", &assigned_nick), ("channel", &ch_name)],
                        ),
                    );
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
                    if !st.has_permission(user_id, GroupPermission::CreateChannel) {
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
                    Some(pw) => {
                        match tokio::task::spawn_blocking(move || net::hash_channel_password(&pw))
                            .await
                        {
                            Ok(Ok(h)) => Some(h),
                            _ => {
                                let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                                    message: tr.t("err.pw_hash_failed"),
                                });
                                continue;
                            }
                        }
                    }
                    None => None,
                };

                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::CreateChannel)
                    || st.channels.len() >= MAX_CHANNELS
                {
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
                let next_id = st
                    .channels
                    .keys()
                    .copied()
                    .max()
                    .unwrap_or(1)
                    .saturating_add(1);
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
                            allowed_groups: Vec::new(),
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
                let pw_plain = password
                    .map(|p| p.trim().to_string())
                    .filter(|p| !p.is_empty());
                let pw_hash = match pw_plain {
                    Some(pw) => {
                        match tokio::task::spawn_blocking(move || net::hash_channel_password(&pw))
                            .await
                        {
                            Ok(Ok(h)) => Some(h),
                            _ => continue,
                        }
                    }
                    None => None,
                };
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::EditChannel) {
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
                st.enforce_channel_access();
                st.broadcast_state();
                st.broadcast_notice(format!("Channel updated: {clean_name}"));
            }
            ClientControlMsg::UpdateChannelPermissions {
                room_id,
                permissions,
            } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::ManageChannelPermissions)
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
                st.enforce_channel_access();
                st.broadcast_state();
                st.log(format!(
                    "[PERMISSIONS] #{user_id} {assigned_nick} updated channel #{room_id}"
                ));
            }
            ClientControlMsg::CreateChannelInvite { .. }
            | ClientControlMsg::RevokeChannelInvite { .. } => {
                let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                    message: tr.t("err.channel_invites_removed"),
                });
            }
            ClientControlMsg::DeleteChannel { room_id } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::DeleteChannel) {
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
                for child in st
                    .channels
                    .values_mut()
                    .filter(|c| c.meta.parent_id == Some(room_id))
                {
                    child.meta.parent_id = None;
                }

                st.channels.remove(&room_id);
                st.enforce_channel_access();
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
                if !st.has_permission(user_id, GroupPermission::Kick) {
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
                if !st.has_permission(user_id, GroupPermission::Ban) {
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
                if !st.has_permission(user_id, GroupPermission::Unban) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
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
            ClientControlMsg::WarnUser {
                target_user_id,
                reason,
            } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::Warn) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
                    continue;
                }
                let warning_target = st.clients.get(&target_user_id).map(|target| {
                    (
                        target.identity_id.clone(),
                        target.nick.clone(),
                        target.ctrl_tx.clone(),
                    )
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
                st.broadcast_notice(format!("Warning for {target_nick}: {clean_reason}"));
            }
            ClientControlMsg::TimeoutUser {
                target_user_id,
                duration_secs,
                reason,
            } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::Timeout) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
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
                st.broadcast_notice(format!("{target_nick} timed out for {duration_secs}s"));
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    target_conn.close(4u32.into(), b"timeout");
                });
            }
            ClientControlMsg::SetUserMuted {
                target_user_id,
                muted,
                reason,
            } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::Mute) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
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
            ClientControlMsg::SetUserDeafened {
                target_user_id,
                deafened,
                reason,
            } => {
                let mut st = lock_state(&state);
                if !st.has_permission(user_id, GroupPermission::Deafen) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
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
                if !st.has_permission(user_id, GroupPermission::Move) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.admin_move"),
                    });
                    continue;
                }
                let target_can_access = st
                    .clients
                    .get(&target_user_id)
                    .is_some_and(|target| st.can_access_channel(target, room_id));
                if !target_can_access
                    || (room_id != DEFAULT_ROOM_ID
                        && !st.channel_permission(target_user_id, room_id, "join"))
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.move_target_denied"),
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

                let mut old_share: Option<(u64, u16)> = None;
                let moved_info = if let Some(target) = st.clients.get_mut(&target_user_id) {
                    if target.room_id != room_id {
                        let prev_room = target.room_id;
                        if let Some(share_id) = target.screen_sharing.take() {
                            old_share = Some((share_id, prev_room));
                        }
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

                if let Some((share_id, prev_room)) = old_share {
                    for peer in st.clients.values_mut() {
                        if peer.user_id != target_user_id && peer.room_id == prev_room {
                            peer.send_or_drop(ServerControlMsg::ScreenShareStopped {
                                share_id,
                                sender_id: target_user_id,
                                room_id: prev_room,
                            });
                        }
                    }
                }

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
                    st.broadcast_channel_move(
                        room_id,
                        target_user_id,
                        tr.tf(
                            "notice.moved_by_admin",
                            &[
                                ("nick", &assigned_nick),
                                ("target_nick", &target_nick),
                                ("channel", &ch_name),
                            ],
                        ),
                    );
                }
            }
            // Removed features. Still accepted and ignored so older clients are not disconnected.
            ClientControlMsg::EditChat { .. }
            | ClientControlMsg::DeleteChat { .. }
            | ClientControlMsg::ReactChat { .. } => {}
            ClientControlMsg::StartScreenShare {
                share_id,
                has_app_audio,
            } => {
                let mut st = lock_state(&state);
                if !st.screen_share.enabled {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: "Screen sharing is disabled by the server.".into(),
                    });
                    continue;
                }
                let (room_id, sender_nick) = match st.clients.get_mut(&user_id) {
                    Some(client) => {
                        client.screen_sharing = Some(share_id);
                        (client.room_id, client.nick.clone())
                    }
                    None => continue,
                };
                st.broadcast_state();
                for client in st.clients.values_mut() {
                    if client.user_id != user_id && client.room_id == room_id {
                        client.send_or_drop(ServerControlMsg::ScreenShareStarted {
                            share_id,
                            sender_id: user_id,
                            sender_nick: sender_nick.clone(),
                            room_id,
                            has_app_audio,
                        });
                    }
                }
            }
            ClientControlMsg::SendScreenFrame {
                share_id,
                sequence,
                mime,
                width,
                height,
                data_base64,
                has_app_audio,
            } => {
                let mut st = lock_state(&state);
                if !st.screen_share.enabled
                    || data_base64.len() > protocol::MAX_CONTROL_FRAME
                    || !matches!(mime.as_str(), "image/jpeg" | "image/webp")
                {
                    continue;
                }
                let room_id = match st.clients.get(&user_id) {
                    Some(client) => client.room_id,
                    None => continue,
                };
                let width = width.min(st.screen_share.max_width);
                let height = height.min(st.screen_share.max_height);
                for client in st.clients.values_mut() {
                    if client.user_id != user_id && client.room_id == room_id {
                        client.send_or_drop(ServerControlMsg::ScreenFrame {
                            share_id,
                            sender_id: user_id,
                            room_id,
                            sequence,
                            mime: mime.clone(),
                            width,
                            height,
                            data_base64: data_base64.clone(),
                            has_app_audio,
                        });
                    }
                }
            }
            ClientControlMsg::SendScreenAudioFrame {
                share_id,
                sequence,
                sample_rate,
                pcm_s16le_base64,
            } => {
                let mut st = lock_state(&state);
                if !st.screen_share.enabled
                    || pcm_s16le_base64.len() > 65536
                    || !(8000..=48000).contains(&sample_rate)
                {
                    continue;
                }
                let room_id = match st.clients.get(&user_id) {
                    Some(client) => client.room_id,
                    None => continue,
                };
                for client in st.clients.values_mut() {
                    if client.user_id != user_id && client.room_id == room_id {
                        client.send_or_drop(ServerControlMsg::ScreenAudioFrame {
                            share_id,
                            sender_id: user_id,
                            room_id,
                            sequence,
                            sample_rate,
                            pcm_s16le_base64: pcm_s16le_base64.clone(),
                        });
                    }
                }
            }
            ClientControlMsg::StopScreenShare { share_id } => {
                let mut st = lock_state(&state);
                let Some((room_id, active_share)) = st.clients.get_mut(&user_id).map(|client| {
                    let prev = client.screen_sharing.take();
                    (client.room_id, prev)
                }) else {
                    continue;
                };
                if active_share.is_some() {
                    st.broadcast_state();
                }
                for client in st.clients.values_mut() {
                    if client.user_id != user_id && client.room_id == room_id {
                        client.send_or_drop(ServerControlMsg::ScreenShareStopped {
                            share_id,
                            sender_id: user_id,
                            room_id,
                        });
                    }
                }
            }
            ClientControlMsg::RequestScreenKeyframe { target_user_id } => {
                let st = lock_state(&state);
                let Some(my_room) = st.clients.get(&user_id).map(|c| c.room_id) else {
                    continue;
                };
                if let Some(target) = st.clients.get(&target_user_id) {
                    if target.room_id == my_room && target.screen_sharing.is_some() {
                        target.send_or_drop(ServerControlMsg::ScreenKeyframeRequested {
                            requester_id: user_id,
                        });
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
                if !st.has_permission(user_id, GroupPermission::Poke) {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
                    });
                    continue;
                }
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
                if !st.has_permission(user_id, GroupPermission::Chat)
                    || (valid_image.is_some()
                        && !st.has_permission(user_id, GroupPermission::SendImages))
                    || (scope == ChatScope::Channel
                        && !st.channel_permission(user_id, sender_room, "chat"))
                {
                    let _ = ctrl_tx.try_send(ServerControlMsg::Error {
                        message: tr.t("err.permission_denied"),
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
                        st.broadcast_chat(&chat);
                    }
                    ChatScope::Channel => {
                        if let Some(ch) = st.channels.get_mut(&sender_room) {
                            if ch.history.len() >= MAX_HISTORY {
                                ch.history.pop_front();
                            }
                            ch.history.push_back(chat.clone());
                        }
                        st.broadcast_chat(&chat);
                    }
                }
            }
        }
    }

    dgram_task.abort();
    uni_task.abort();
    video_writer_task.abort();
    {
        let mut st = lock_state(&state);
        if let Some(removed) = st.clients.remove(&user_id) {
            if let Some(share_id) = removed.screen_sharing {
                for peer in st.clients.values_mut() {
                    if peer.room_id == removed.room_id {
                        peer.send_or_drop(ServerControlMsg::ScreenShareStopped {
                            share_id,
                            sender_id: user_id,
                            room_id: removed.room_id,
                        });
                    }
                }
            }
        }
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
        let groups_path = opts.data_dir.join(GROUPS_FILE);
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
        let groups = load_groups(&groups_path)?;
        let bans = load_bans(&bans_path);
        let audit_logs = load_admin_audit(&audit_path);

        let state = Arc::new(Mutex::new(ServerState {
            voice: Arc::default(),
            monitor: ProcessMonitor::new(false),
            started_at: Instant::now(),
            running: true,
            print_stdout: opts.print_stdout,
            tr: Arc::clone(&tr),
            next_user_id: 1,
            next_msg_id: 1,
            next_log_seq: 0,
            server_name: server_meta.name,
            server_info: server_meta.info,
            max_clients: server_meta.max_clients,
            screen_share: server_meta.screen_share.sanitized(),
            server_password: server_meta.password.trim().to_string(),
            server_info_path,
            admin_token: admin_token.clone(),
            admin_token_path: token_path,
            admin_identities,
            groups,
            groups_path,
            bans,
            timeouts: HashMap::new(),
            warnings: HashMap::new(),
            total_conns: 0,
            ip_conns: HashMap::new(),
            auth_failures: HashMap::new(),
            channels,
            clients: HashMap::new(),
            published: sync::Published::default(),
            state_changed: Arc::default(),
            server_history: VecDeque::new(),
            logs: VecDeque::new(),
            audit_logs,
            channels_path,
            admins_path,
            bans_path,
            audit_path,
        }));

        // Raised only for NAT-heavy networks or load tests from one machine.
        let max_conns_per_ip = std::env::var("SQUADTALK_MAX_CONNS_PER_IP")
            .ok()
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(DEFAULT_MAX_CONNS_PER_IP);

        {
            let mut st = lock_state(&state);
            st.log(tr.tf("server.started", &[("addr", &local_addr.to_string())]));
            st.log(tr.t("server.tls_loaded"));
        }

        let shutdown = Arc::new(Notify::new());
        let accept_endpoint = endpoint.clone();
        let accept_state = Arc::clone(&state);
        let accept_shutdown = Arc::clone(&shutdown);

        let state_changed = Arc::clone(&lock_state(&state).state_changed);
        let publisher = tokio::spawn(sync::run_publisher(Arc::clone(&state), state_changed));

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
                                || ip_count >= max_conns_per_ip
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
            publisher.abort();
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
        let ip: IpAddr = ip_str.trim().parse().map_err(|_| tr.t("err.invalid_ip"))?;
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
