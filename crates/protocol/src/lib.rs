pub mod p2p;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const PROTOCOL_VERSION: u8 = 2;
pub const SAMPLE_RATE: u32 = 48_000;
/// 20 ms przy 48 kHz
pub const FRAME_SAMPLES: usize = 960;
/// Bezpiecznie poniżej minimalnego MTU datagramów QUIC
pub const MAX_UDP_PACKET: usize = 1200;
pub const HEADER_LEN: usize = 16;

pub const MAX_CONTROL_FRAME: usize = 3 * 1024 * 1024;
pub const MAX_SCREEN_FRAME_BYTES: usize = 4 * 1024 * 1024;
pub const SCREEN_FRAME_MAGIC: &[u8; 4] = b"SQSF";
pub const SCREEN_FRAME_VERSION: u8 = 1;
pub const SCREEN_FRAME_HEADER_LEN: usize = 30;
pub const SCREEN_CODEC_JPEG: u8 = 1;
pub const SCREEN_CODEC_WEBP: u8 = 2;
pub const SCREEN_CODEC_H264_KEY: u8 = 3;
pub const SCREEN_CODEC_H264_DELTA: u8 = 4;
pub const DEFAULT_SCREEN_MAX_WIDTH: u32 = 1920;
pub const DEFAULT_SCREEN_MAX_HEIGHT: u32 = 1080;
pub const DEFAULT_SCREEN_MAX_FPS: u32 = 60;
pub const DEFAULT_SCREEN_MAX_QUALITY: u8 = 90;
pub const DEFAULT_SCREEN_MAX_BANDWIDTH_MBPS: u32 = 25;
pub const MAX_IMAGE_DATA_URL_LEN: usize = 2_450_000;
pub const MAX_IMAGE_RAW_BYTES: usize = 1_800_000;
pub const MAX_IMAGE_DIMENSION: usize = 2560;
pub const MAX_IMAGE_PIXELS: u64 = 4_194_304;
pub const MAX_CHAT_TEXT_LEN: usize = 1000;
pub const MAX_NICK_LEN: usize = 24;
pub const MAX_CHANNEL_NAME_LEN: usize = 32;
pub const MAX_CHANNEL_DESC_LEN: usize = 120;
pub const MAX_KICK_REASON_LEN: usize = 120;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("pakiet jest za krótki ({0} B)")]
    TooShort(usize),
    #[error("pakiet przekracza limit ({0} B)")]
    PacketTooLarge(usize),
    #[error("nieobsługiwana wersja protokołu: {0}")]
    UnsupportedVersion(u8),
    #[error("nieznany typ pakietu: {0}")]
    UnknownPacketType(u8),
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketType {
    Voice = 3,
    ScreenAudio = 4,
}

impl TryFrom<u8> for PacketType {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            3 => Ok(Self::Voice),
            4 => Ok(Self::ScreenAudio),
            other => Err(ProtocolError::UnknownPacketType(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    pub version: u8,
    pub packet_type: PacketType,
    pub room_id: u16,
    pub sender_id: u32,
    pub seq: u32,
    pub timestamp: u32,
}

impl PacketHeader {
    pub fn voice(room_id: u16, sender_id: u32, seq: u32, timestamp: u32) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            packet_type: PacketType::Voice,
            room_id,
            sender_id,
            seq,
            timestamp,
        }
    }

    pub fn screen_audio(room_id: u16, sender_id: u32, seq: u32, timestamp: u32) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            packet_type: PacketType::ScreenAudio,
            room_id,
            sender_id,
            seq,
            timestamp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenFrameHeader {
    pub share_id: u64,
    pub sender_id: u32,
    pub sequence: u32,
    pub width: u16,
    pub height: u16,
    pub codec: u8,
    pub payload_len: u32,
}

impl ScreenFrameHeader {
    pub fn encode(&self, out: &mut [u8; SCREEN_FRAME_HEADER_LEN]) {
        out[0..4].copy_from_slice(SCREEN_FRAME_MAGIC);
        out[4] = SCREEN_FRAME_VERSION;
        out[5..13].copy_from_slice(&self.share_id.to_be_bytes());
        out[13..17].copy_from_slice(&self.sender_id.to_be_bytes());
        out[17..21].copy_from_slice(&self.sequence.to_be_bytes());
        out[21..23].copy_from_slice(&self.width.to_be_bytes());
        out[23..25].copy_from_slice(&self.height.to_be_bytes());
        out[25] = self.codec;
        out[26..30].copy_from_slice(&self.payload_len.to_be_bytes());
    }

    pub fn decode(buf: &[u8; SCREEN_FRAME_HEADER_LEN]) -> Option<Self> {
        if &buf[0..4] != SCREEN_FRAME_MAGIC || buf[4] != SCREEN_FRAME_VERSION {
            return None;
        }
        let codec = buf[25];
        if !(SCREEN_CODEC_JPEG..=SCREEN_CODEC_H264_DELTA).contains(&codec) {
            return None;
        }
        let payload_len = u32::from_be_bytes([buf[26], buf[27], buf[28], buf[29]]);
        if payload_len == 0 || payload_len as usize > MAX_SCREEN_FRAME_BYTES {
            return None;
        }
        Some(Self {
            share_id: u64::from_be_bytes([
                buf[5], buf[6], buf[7], buf[8], buf[9], buf[10], buf[11], buf[12],
            ]),
            sender_id: u32::from_be_bytes([buf[13], buf[14], buf[15], buf[16]]),
            sequence: u32::from_be_bytes([buf[17], buf[18], buf[19], buf[20]]),
            width: u16::from_be_bytes([buf[21], buf[22]]),
            height: u16::from_be_bytes([buf[23], buf[24]]),
            codec,
            payload_len,
        })
    }
}

pub fn encode(
    header: &PacketHeader,
    payload: &[u8],
    out: &mut [u8],
) -> Result<usize, ProtocolError> {
    let total = HEADER_LEN + payload.len();
    if total > out.len() || total > MAX_UDP_PACKET {
        return Err(ProtocolError::PacketTooLarge(total));
    }

    out[0] = header.version;
    out[1] = header.packet_type as u8;
    out[2..4].copy_from_slice(&header.room_id.to_be_bytes());
    out[4..8].copy_from_slice(&header.sender_id.to_be_bytes());
    out[8..12].copy_from_slice(&header.seq.to_be_bytes());
    out[12..16].copy_from_slice(&header.timestamp.to_be_bytes());

    if !payload.is_empty() {
        out[HEADER_LEN..total].copy_from_slice(payload);
    }

    Ok(total)
}

pub fn decode(buf: &[u8]) -> Result<(PacketHeader, &[u8]), ProtocolError> {
    if buf.len() < HEADER_LEN {
        return Err(ProtocolError::TooShort(buf.len()));
    }
    if buf.len() > MAX_UDP_PACKET {
        return Err(ProtocolError::PacketTooLarge(buf.len()));
    }

    let version = buf[0];
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion(version));
    }

    let header = PacketHeader {
        version,
        packet_type: PacketType::try_from(buf[1])?,
        room_id: u16::from_be_bytes([buf[2], buf[3]]),
        sender_id: u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]),
        seq: u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]),
        timestamp: u32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]),
    };

    Ok((header, &buf[HEADER_LEN..]))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub id: u16,
    pub name: String,
    pub desc: String,
    pub has_password: bool,
    pub is_default: bool,
    pub max_users: u16,
    #[serde(default)]
    pub min_role: ServerRole,
    #[serde(default)]
    pub parent_id: Option<u16>,
    #[serde(default)]
    pub permissions: ChannelPermissions,
    #[serde(default)]
    pub allowed_groups: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum GroupPermission {
    Join,
    Speak,
    Chat,
    SendImages,
    Poke,
    ReactChat,
    EditOwnMessages,
    DeleteOwnMessages,
    CreateChannel,
    EditChannel,
    DeleteChannel,
    ManageChannelPermissions,
    Mute,
    Deafen,
    Move,
    Kick,
    Ban,
    Unban,
    Warn,
    Timeout,
    EditOthersMessages,
    DeleteOthersMessages,
    ManageGroups,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerGroup {
    pub id: String,
    pub name: String,
    pub permissions: Vec<GroupPermission>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPermissions {
    pub can_join: bool,
    pub can_speak: bool,
    pub can_chat: bool,
    pub can_mute: bool,
    pub can_move: bool,
    pub can_manage: bool,
}

impl Default for ChannelPermissions {
    fn default() -> Self {
        Self {
            can_join: true,
            can_speak: true,
            can_chat: true,
            can_mute: false,
            can_move: false,
            can_manage: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum ServerRole {
    User,
    Moderator,
    Administrator,
    Owner,
}

impl Default for ServerRole {
    fn default() -> Self {
        Self::User
    }
}

fn default_screen_max_quality() -> u8 {
    DEFAULT_SCREEN_MAX_QUALITY
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScreenShareSettings {
    pub enabled: bool,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u32,
    #[serde(default = "default_screen_max_quality")]
    pub max_quality: u8,
    pub max_bandwidth_mbps: u32,
}

impl Default for ScreenShareSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_width: DEFAULT_SCREEN_MAX_WIDTH,
            max_height: DEFAULT_SCREEN_MAX_HEIGHT,
            max_fps: DEFAULT_SCREEN_MAX_FPS,
            max_quality: DEFAULT_SCREEN_MAX_QUALITY,
            max_bandwidth_mbps: DEFAULT_SCREEN_MAX_BANDWIDTH_MBPS,
        }
    }
}

impl ScreenShareSettings {
    pub fn sanitized(mut self) -> Self {
        self.max_width = self.max_width.clamp(640, 7680);
        self.max_height = self.max_height.clamp(360, 4320);
        self.max_fps = self.max_fps.clamp(1, 120);
        self.max_quality = self.max_quality.clamp(10, 100);
        self.max_bandwidth_mbps = self.max_bandwidth_mbps.clamp(1, 500);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
    pub user_id: u32,
    pub identity_id: String,
    pub nick: String,
    pub room_id: u16,
    pub muted: bool,
    pub deafened: bool,
    pub is_admin: bool,
    #[serde(default)]
    pub screen_sharing: bool,
    #[serde(default)]
    pub role: ServerRole,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub effective_permissions: Vec<GroupPermission>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChatScope {
    Server,
    Channel,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInvite {
    pub code: String,
    pub room_id: u16,
    pub expires_at_ms: Option<u64>,
    pub max_uses: u16,
    pub uses: u16,
    pub role: ServerRole,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AdminAuditEntry {
    pub seq: u64,
    pub time_ms: u64,
    pub actor_user_id: u32,
    pub actor_nick: String,
    pub action: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: u64,
    pub scope: ChatScope,
    pub room_id: u16,
    pub sender_id: u32,
    pub sender_nick: String,
    pub text: String,
    pub image_data_url: Option<String>,
    pub image_name: Option<String>,
    pub timestamp_ms: u64,
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub reactions: Vec<ChatReaction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChatReaction {
    pub user_id: u32,
    pub emoji: String,
}

/// Server performance snapshot. Voice counters grow since server start.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStats {
    pub uptime_ms: u64,
    pub cpu_pct: Option<f32>,
    pub memory_bytes: u64,
    pub clients: u32,
    pub channels: u32,
    pub voice_in_packets: u64,
    pub voice_in_bytes: u64,
    pub voice_out_packets: u64,
    pub voice_out_bytes: u64,
    pub voice_rate_limited: u64,
    pub voice_send_errors: u64,
    pub avg_rtt_ms: u32,
    pub max_rtt_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientControlMsg {
    #[serde(rename_all = "camelCase")]
    Hello {
        nick: String,
        public_key_hex: String,
        signature_hex: String,
        muted: bool,
        deafened: bool,
        #[serde(default)]
        password: Option<String>,
        /// The client understands `ServerControlMsg::StateDelta`.
        #[serde(default)]
        supports_delta: bool,
        #[serde(default)]
        initial_room_id: Option<u16>,
        #[serde(default)]
        initial_room_name: Option<String>,
        #[serde(default)]
        initial_room_password: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ClaimAdmin {
        token: String,
    },
    ConfirmAdmin {
        token: String,
        operation: String,
    },
    SetUserRole {
        target_user_id: u32,
        role: ServerRole,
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
        #[serde(default)]
        screen_share: Option<ScreenShareSettings>,
    },
    StartScreenShare {
        share_id: u64,
        #[serde(default)]
        has_app_audio: bool,
    },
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
    RequestScreenKeyframe {
        target_user_id: u32,
    },
    RotateAdminToken,
    /// Only send when `Welcome::supports_stats` is set; older servers drop unknown messages.
    GetServerStats,
    CheckServerUpdate,
    ApplyServerUpdate,
    #[serde(rename_all = "camelCase")]
    SwitchRoom {
        room_id: u16,
        password: Option<String>,
        #[serde(default)]
        invite_code: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    CreateChannel {
        name: String,
        desc: String,
        password: Option<String>,
        max_users: u16,
        #[serde(default)]
        min_role: ServerRole,
        #[serde(default)]
        parent_id: Option<u16>,
        #[serde(default)]
        permissions: ChannelPermissions,
    },
    #[serde(rename_all = "camelCase")]
    DeleteChannel {
        room_id: u16,
    },
    UpdateChannelPermissions {
        room_id: u16,
        permissions: ChannelPermissions,
    },
    UpdateChannel {
        room_id: u16,
        name: String,
        desc: String,
        password: Option<String>,
        max_users: u16,
        min_role: ServerRole,
        parent_id: Option<u16>,
    },
    CreateChannelInvite {
        room_id: u16,
        max_uses: u16,
        expires_in_secs: u32,
        role: ServerRole,
    },
    RevokeChannelInvite {
        code: String,
    },
    #[serde(rename_all = "camelCase")]
    KickUser {
        target_user_id: u32,
        reason: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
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
    #[serde(rename_all = "camelCase")]
    MoveUser {
        target_user_id: u32,
        room_id: u16,
    },
    #[serde(rename_all = "camelCase")]
    SetStatus {
        muted: bool,
        deafened: bool,
    },
    Ping {
        nonce: u64,
        sent_at_ms: u64,
    },
    #[serde(rename_all = "camelCase")]
    SendChat {
        scope: ChatScope,
        text: String,
        image_data_url: Option<String>,
        image_name: Option<String>,
    },
    EditChat {
        message_id: u64,
        text: String,
    },
    DeleteChat {
        message_id: u64,
    },
    ReactChat {
        message_id: u64,
        emoji: String,
    },
    #[serde(rename_all = "camelCase")]
    PokeUser {
        target_user_id: u32,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerControlMsg {
    #[serde(rename_all = "camelCase")]
    AuthChallenge {
        challenge_hex: String,
    },
    #[serde(rename_all = "camelCase")]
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
    ScreenKeyframeRequested {
        requester_id: u32,
    },
    #[serde(rename_all = "camelCase")]
    Welcome {
        user_id: u32,
        identity_id: String,
        nick: String,
        room_id: u16,
        channels: Vec<ChannelInfo>,
        users: Vec<UserInfo>,
        #[serde(default)]
        groups: Vec<ServerGroup>,
        server_history: Vec<ChatMessage>,
        channel_history: Vec<ChatMessage>,
        #[serde(default)]
        server_name: String,
        #[serde(default)]
        server_info: String,
        #[serde(default)]
        max_clients: u32,
        #[serde(default)]
        supports_stats: bool,
        #[serde(default)]
        screen_share: ScreenShareSettings,
    },
    ServerStats {
        stats: ServerStats,
    },
    #[serde(rename_all = "camelCase")]
    StateUpdated {
        channels: Vec<ChannelInfo>,
        users: Vec<UserInfo>,
        #[serde(default)]
        groups: Vec<ServerGroup>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_clients: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen_share: Option<ScreenShareSettings>,
    },
    /// Changes since the previous state; `None` means unchanged. Sent only to
    /// clients that set `Hello::supports_delta`.
    #[serde(rename_all = "camelCase")]
    StateDelta {
        users: Vec<UserInfo>,
        removed_user_ids: Vec<u32>,
        channels: Option<Vec<ChannelInfo>>,
        groups: Option<Vec<ServerGroup>>,
    },
    ChannelInviteCreated {
        invite: ChannelInvite,
    },
    #[serde(rename_all = "camelCase")]
    JoinedRoom {
        room_id: u16,
        history: Vec<ChatMessage>,
    },
    ChatBroadcast(ChatMessage),
    #[serde(rename_all = "camelCase")]
    Notice {
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    Kicked {
        reason: String,
    },
    AdminSessionConfirmed {
        expires_at_ms: u64,
        operation: String,
    },
    ForcedStatus {
        muted: bool,
        deafened: bool,
        reason: Option<String>,
    },
    Pong {
        nonce: u64,
        sent_at_ms: u64,
    },
    ServerUpdateStatus {
        current_version: String,
        latest_version: String,
        has_update: bool,
        installed: bool,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        message: String,
    },
}

/// Wstępna walidacja prefixu Data URL (serwer wykonuje dodatkowo pełne dekodowanie i kontrolę wymiarów).
pub fn split_image_data_url(url: &str) -> Option<(&'static str, &str)> {
    if url.len() > MAX_IMAGE_DATA_URL_LEN {
        return None;
    }
    const ALLOWED: &[(&str, &str)] = &[
        ("data:image/png;base64,", "png"),
        ("data:image/jpeg;base64,", "jpeg"),
        ("data:image/webp;base64,", "webp"),
        ("data:image/gif;base64,", "gif"),
    ];
    for &(prefix, kind) in ALLOWED {
        if let Some(payload) = url.strip_prefix(prefix) {
            if !payload.is_empty()
                && payload
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
            {
                return Some((kind, payload));
            }
        }
    }
    None
}

pub mod relay;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_frame_header_roundtrip() {
        let hdr = ScreenFrameHeader {
            share_id: 987_654_321,
            sender_id: 42,
            sequence: 1337,
            width: 1920,
            height: 1080,
            codec: SCREEN_CODEC_JPEG,
            payload_len: 123_456,
        };
        let mut buf = [0u8; SCREEN_FRAME_HEADER_LEN];
        hdr.encode(&mut buf);
        assert_eq!(ScreenFrameHeader::decode(&buf), Some(hdr));

        buf[0] = b'X';
        assert_eq!(ScreenFrameHeader::decode(&buf), None);
    }

    #[test]
    fn packet_type_supports_screen_audio() {
        let hdr = PacketHeader::screen_audio(2, 9, 77, 1234);
        let mut buf = [0u8; MAX_UDP_PACKET];
        let len = encode(&hdr, b"opus", &mut buf).unwrap();
        let (decoded, payload) = decode(&buf[..len]).unwrap();
        assert_eq!(decoded, hdr);
        assert_eq!(payload, b"opus");
    }
}
