#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(test)]
mod session_tests;
mod updater;
const DEFAULT_RELAY_ADDR: &str = "relay.squadtalk.eu:8799";

fn resolve_relay_addr(input: &str) -> Result<std::net::SocketAddr, String> {
    let addr = input.trim();
    if addr.is_empty() {
        return resolve_relay_addr(DEFAULT_RELAY_ADDR);
    }
    if let Ok(parsed) = addr.parse::<std::net::SocketAddr>() {
        return Ok(parsed);
    }
    addr.to_socket_addrs()
        .map_err(|e| format!("Failed to resolve relay address \"{addr}\": {e}"))?
        .next()
        .ok_or_else(|| format!("Relay address \"{addr}\" did not resolve to an IP"))
}
use std::net::ToSocketAddrs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use client_core::{
    list_audio_devices, list_screen_audio_sources as core_list_screen_audio_sources,
    list_screen_capture_sources as core_list_screen_capture_sources, run_voice_session,
    AudioSettings, ClientCommand, ClientConfig, ClientEvent, LinkStats, ProcessMonitor,
    ScreenAudioCaptureMode, ScreenAudioSource, ScreenCaptureSource, SfxKind,
};
use protocol::{
    ChannelInfo, ChannelPermissions, ChatMessage, ChatScope, ServerGroup, ServerRole, ServerStats,
    UserInfo,
};
use serde::{Deserialize, Serialize};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Emitter;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tokio::sync::{mpsc, watch};

const MAX_LOCAL_CHAT: usize = 100;
const MAX_LOCAL_LOGS: usize = 40;
struct TrayMenuItems {
    show: MenuItem<tauri::Wry>,
    mute: MenuItem<tauri::Wry>,
    deafen: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}
const TRAY_ID: &str = "main-tray";

/// Tabela zlokalizowanych tekstów po stronie natywnej (tray, okna dialogowe, tytuły okien).
/// Wypełniana przez interfejs (`set_native_strings`) przy starcie i przy zmianie języka;
/// brakujące klucze używają angielskich wartości domyślnych podanych w miejscu użycia.
fn native_strings() -> &'static Mutex<std::collections::HashMap<String, String>> {
    static STRINGS: OnceLock<Mutex<std::collections::HashMap<String, String>>> = OnceLock::new();
    STRINGS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// Zwraca tekst dla klucza `key` w aktualnym języku lub `default`, gdy brak tłumaczenia.
fn ns(key: &str, default: &str) -> String {
    native_strings()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .cloned()
        .unwrap_or_else(|| default.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayVisual {
    Offline,
    Idle,
    Speaking,
    Muted,
    Deafened,
}

#[derive(Debug, Clone, Copy)]
struct TrayColorConfig {
    idle: [u8; 4],
    speaking: [u8; 4],
}

fn tray_colors() -> &'static Mutex<TrayColorConfig> {
    static COLORS: OnceLock<Mutex<TrayColorConfig>> = OnceLock::new();
    COLORS.get_or_init(|| {
        Mutex::new(TrayColorConfig {
            idle: [20, 184, 166, 255],
            speaking: [52, 211, 153, 255],
        })
    })
}

fn parse_hex_rgba(hex: &str) -> Option<[u8; 4]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some([r, g, b, 255])
}

fn shift_rgba(c: [u8; 4], delta: i16) -> [u8; 4] {
    let f = |v: u8| (v as i16 + delta).clamp(0, 255) as u8;
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

/// Generuje ikonę 32×32 RGBA w pamięci (zero zewnętrznych plików .ico/.png).
fn build_tray_icon(visual: TrayVisual) -> Image<'static> {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    let colors = *tray_colors().lock().unwrap_or_else(|e| e.into_inner());
    let (fill, ring, glow) = match visual {
        TrayVisual::Offline => ([100, 116, 139, 255], [71, 85, 105, 255], false),
        TrayVisual::Idle => (colors.idle, shift_rgba(colors.idle, -30), false),
        TrayVisual::Speaking => (colors.speaking, shift_rgba(colors.speaking, 65), true),
        TrayVisual::Muted => ([245, 158, 11, 255], [253, 230, 138, 255], false),
        TrayVisual::Deafened => ([239, 68, 68, 255], [254, 202, 202, 255], false),
    };

    let c = (SIZE as f32 - 1.0) / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = (y * SIZE + x) * 4;

            if dist <= 10.5 {
                rgba[idx..idx + 4].copy_from_slice(&fill);
            } else if dist <= 13.2 {
                rgba[idx..idx + 4].copy_from_slice(&ring);
            } else if glow && dist <= 15.5 {
                let alpha = ((15.5 - dist) / 2.3 * 180.0).clamp(0.0, 180.0) as u8;
                rgba[idx] = fill[0];
                rgba[idx + 1] = fill[1];
                rgba[idx + 2] = fill[2];
                rgba[idx + 3] = alpha;
            }
        }
    }

    Image::new_owned(rgba, SIZE as u32, SIZE as u32)
}

fn update_tray_visual(app: &AppHandle, cache: &Arc<Mutex<TrayVisual>>, next: TrayVisual) {
    let changed = {
        let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
        if *g == next {
            false
        } else {
            *g = next;
            true
        }
    };

    let (is_muted, is_deaf) = {
        let st = app.state::<AppState>();
        let s = st.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        (s.muted, s.deafened)
    };

    if let Some(items) = app.try_state::<TrayMenuItems>() {
        let mute_label = if is_muted {
            ns("tray.muteOn", "● Mic Mute: ON")
        } else {
            ns("tray.muteOff", "○ Mic Mute: OFF")
        };
        let deaf_label = if is_deaf {
            ns("tray.deafenOn", "● Away: ON")
        } else {
            ns("tray.deafenOff", "○ Away: OFF")
        };
        let _ = items.show.set_text(ns("tray.show", "Show / Hide window"));
        let _ = items.quit.set_text(ns("tray.quit", "Quit SquadTalk"));
        let _ = items.mute.set_text(mute_label);
        let _ = items.deafen.set_text(deaf_label);
    }

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if changed {
            let _ = match next {
                TrayVisual::Muted => tray.set_icon(Some(tauri::image::Image::new_owned(
                    include_bytes!("../icons/tray-muted.rgba").to_vec(),
                    32,
                    32,
                ))),
                TrayVisual::Deafened => tray.set_icon(Some(tauri::image::Image::new_owned(
                    include_bytes!("../icons/tray-deafened.rgba").to_vec(),
                    32,
                    32,
                ))),
                _ => tray.set_icon(Some(build_tray_icon(next))),
            };
        }
        let tip = tray_tooltip(next, is_muted, is_deaf);
        let _ = tray.set_tooltip(Some(&tip));
    }
}

/// Tooltip ikony w zasobniku (zlokalizowany).
fn tray_tooltip(visual: TrayVisual, is_muted: bool, is_deaf: bool) -> String {
    let mic = if is_muted {
        ns("tray.micMuted", "MUTED")
    } else {
        ns("tray.micOn", "ON")
    };
    let audio = if is_deaf {
        ns("tray.audioDeafened", "SOUND OFF")
    } else {
        ns("tray.audioOn", "ON")
    };
    let tpl = match visual {
        TrayVisual::Offline => ns(
            "tray.tipOffline",
            "SquadTalk — Disconnected | Mic: {mic} | Audio: {audio}",
        ),
        TrayVisual::Speaking => ns(
            "tray.tipSpeaking",
            "SquadTalk — Speaking | Mic: {mic} | Audio: {audio}",
        ),
        _ => ns(
            "tray.tipConnected",
            "SquadTalk — Connected | Mic: {mic} | Audio: {audio}",
        ),
    };
    tpl.replace("{mic}", &mic).replace("{audio}", &audio)
}

fn compute_tray_visual(connected: bool, muted: bool, deafened: bool, speaking: bool) -> TrayVisual {
    if deafened {
        TrayVisual::Deafened
    } else if muted {
        TrayVisual::Muted
    } else if !connected {
        TrayVisual::Offline
    } else if speaking {
        TrayVisual::Speaking
    } else {
        TrayVisual::Idle
    }
}

struct SessionSlot {
    id: u64,
    tx: mpsc::UnboundedSender<ClientCommand>,
}

#[derive(Default)]
struct SessionLifecycle {
    updating: bool,
    p2p_starting: bool,
    completions: Vec<watch::Receiver<bool>>,
    p2p_completions: Vec<watch::Receiver<bool>>,
}

struct UpdateGuard<'a>(&'a Mutex<SessionLifecycle>);

impl Drop for UpdateGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).updating = false;
    }
}

fn begin_update(state: &AppState) -> Result<UpdateGuard<'_>, String> {
    let mut lifecycle = state
        .session_lifecycle
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if lifecycle.updating {
        return Err(ns(
            "connection.updateAlreadyRunning",
            "An update is already in progress.",
        ));
    }
    if lifecycle.p2p_starting {
        return Err(ns(
            "connection.p2pStarting",
            "Wait for the P2P connection to finish starting.",
        ));
    }
    lifecycle.updating = true;
    Ok(UpdateGuard(&state.session_lifecycle))
}

struct P2pStartGuard<'a>(&'a Mutex<SessionLifecycle>);

impl Drop for P2pStartGuard<'_> {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .p2p_starting = false;
    }
}

fn begin_p2p_start(lifecycle: &Mutex<SessionLifecycle>) -> Result<P2pStartGuard<'_>, String> {
    let mut state = lifecycle.lock().unwrap_or_else(|e| e.into_inner());
    if state.updating {
        return Err(ns(
            "connection.updateInProgress",
            "Cannot connect while an update is in progress.",
        ));
    }
    state.completions.retain(|completion| !*completion.borrow());
    state
        .p2p_completions
        .retain(|completion| !*completion.borrow());
    if !state.completions.is_empty() {
        return Err(ns(
            "connection.disconnectServerFirst",
            "Disconnect from the dedicated server or wait for it to close.",
        ));
    }
    if state.p2p_starting || !state.p2p_completions.is_empty() {
        return Err(ns(
            "connection.disconnectP2pFirst",
            "Disconnect from the P2P session or wait for it to close.",
        ));
    }
    state.p2p_starting = true;
    Ok(P2pStartGuard(lifecycle))
}

fn ensure_server_connect_allowed(lifecycle: &mut SessionLifecycle) -> Result<(), String> {
    if lifecycle.updating {
        return Err(ns(
            "connection.updateInProgress",
            "Cannot connect while an update is in progress.",
        ));
    }
    lifecycle
        .p2p_completions
        .retain(|completion| !*completion.borrow());
    if lifecycle.p2p_starting || !lifecycle.p2p_completions.is_empty() {
        return Err(ns(
            "connection.disconnectP2pFirst",
            "Disconnect from the P2P session or wait for it to close.",
        ));
    }
    Ok(())
}

async fn disconnect_for_update(
    session: &Mutex<Option<SessionSlot>>,
    mut completions: Vec<watch::Receiver<bool>>,
    timeout: std::time::Duration,
) -> Result<(), String> {
    {
        let guard = session.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = guard.as_ref() {
            let _ = slot.tx.send(ClientCommand::Disconnect);
        }
    }
    tokio::time::timeout(timeout, async {
        for completion in &mut completions {
            while !*completion.borrow_and_update() {
                completion.changed().await.map_err(|_| {
                    ns(
                        "connection.disconnectUnconfirmed",
                        "Could not confirm that the voice session disconnected.",
                    )
                })?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| {
        ns(
            "connection.disconnectTimedOut",
            "Timed out waiting for the voice session to disconnect.",
        )
    })?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioDevicesDto {
    inputs: Vec<String>,
    outputs: Vec<String>,
    default_input: Option<String>,
    default_output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioSettingsDto {
    input_device: Option<String>,
    output_device: Option<String>,
    mic_gain: f32,
    master_gain: f32,
    vad_threshold: f32,
    #[serde(default = "default_true")]
    noise_suppression: bool,
    ptt_enabled: bool,
    ptt_vkey: u16,
    #[serde(default)]
    mute_vkey: u16,
    #[serde(default)]
    deafen_vkey: u16,
    #[serde(default = "default_true")]
    sfx_enabled: bool,
    #[serde(default = "default_sfx_vol")]
    sfx_volume: f32,
    #[serde(default = "default_true")]
    sfx_scope_channel_only: bool,
    #[serde(default = "default_speech_guard_strength")]
    speech_guard_strength: f32,
    #[serde(default)]
    auto_leveling: bool,
}

fn default_true() -> bool {
    true
}

fn default_sfx_vol() -> f32 {
    0.65
}

fn default_speech_guard_strength() -> f32 {
    0.75
}

impl From<AudioSettingsDto> for AudioSettings {
    fn from(d: AudioSettingsDto) -> Self {
        Self {
            input_device: d.input_device,
            output_device: d.output_device,
            mic_gain: d.mic_gain,
            master_gain: d.master_gain,
            vad_threshold: d.vad_threshold,
            noise_suppression: d.noise_suppression,
            ptt_enabled: d.ptt_enabled,
            ptt_vkey: d.ptt_vkey,
            mute_vkey: d.mute_vkey,
            deafen_vkey: d.deafen_vkey,
            sfx_enabled: d.sfx_enabled,
            sfx_volume: d.sfx_volume,
            sfx_scope_channel_only: d.sfx_scope_channel_only,
            speech_guard_strength: d.speech_guard_strength,
            auto_leveling: d.auto_leveling,
        }
        .sanitized()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PeerLevelDto {
    sender_id: u32,
    speaking: bool,
    level: f32,
    gain: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogEntryDto {
    seq: u64,
    kind: String,
    text: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct GuiSnapshot {
    #[serde(skip_serializing)]
    session_id: u64,
    connected: bool,
    connection_lost: bool,
    server_addr: String,
    server_name: String,
    server_info: String,
    max_clients: u32,
    fingerprint: String,
    user_id: u32,
    identity_id: String,
    nick: String,
    is_admin: bool,
    room_id: u16,
    muted: bool,
    deafened: bool,
    channels: Vec<ChannelInfo>,
    users: Vec<UserInfo>,
    groups: Vec<ServerGroup>,
    mic_level: f32,
    mic_speaking: bool,
    peer_levels: Vec<PeerLevelDto>,
    rtt_ms: u32,
    packet_loss_pct: f32,
    link_stats: Option<LinkStats>,
    server_stats: Option<ServerStats>,
    server_stats_supported: bool,
    server_update_current: String,
    server_update_latest: String,
    server_update_available: bool,
    server_update_installed: bool,
    server_update_message: String,
    screen_share: protocol::ScreenShareSettings,
    admin_confirm_expires_at_ms: u64,
    admin_confirm_operation: String,
    admin_confirm_seq: u64,
    chat_version: u64,
    logs: Vec<LogEntryDto>,
    last_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatSyncDto {
    chat_version: u64,
    server_messages: Vec<ChatMessage>,
    channel_messages: Vec<ChatMessage>,
}

struct ScreenFrameSlot {
    share_id: u64,
    sender_id: u32,
    sequence: u32,
    width: u16,
    height: u16,
    codec: u8,
    payload: Vec<u8>,
}

struct AppState {
    process_monitor: Mutex<ProcessMonitor>,
    p2p_session: Arc<Mutex<Option<client_core::p2p::P2pSessionHandle>>>,
    last_audio: Mutex<AudioSettings>,
    local_mic_test: Arc<Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>>,
    next_id: Mutex<u64>,
    next_log_seq: Arc<Mutex<u64>>,
    session: Arc<Mutex<Option<SessionSlot>>>,
    session_lifecycle: Mutex<SessionLifecycle>,
    snapshot: Arc<Mutex<GuiSnapshot>>,
    messages: Arc<Mutex<ChatSyncDto>>,
    tray_visual: Arc<Mutex<TrayVisual>>,
    latest_screen_frame: Arc<Mutex<std::collections::VecDeque<ScreenFrameSlot>>>,
}

fn push_log(snap: &mut GuiSnapshot, seq_arc: &Arc<Mutex<u64>>, kind: &str, text: String) {
    let seq = if let Ok(mut g) = seq_arc.lock() {
        *g += 1;
        *g
    } else {
        0
    };
    snap.logs.push(LogEntryDto {
        seq,
        kind: kind.to_string(),
        text,
    });
    if snap.logs.len() > MAX_LOCAL_LOGS {
        let drop_n = snap.logs.len() - MAX_LOCAL_LOGS;
        snap.logs.drain(0..drop_n);
    }
}

fn send_cmd_arc(session: &Arc<Mutex<Option<SessionSlot>>>, cmd: ClientCommand) {
    let guard = session.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = guard.as_ref() {
        let _ = slot.tx.send(cmd);
    }
}

fn send_cmd(state: &State<'_, AppState>, cmd: ClientCommand) -> Result<(), String> {
    send_cmd_arc(&state.session, cmd);
    Ok(())
}

#[tauri::command]
fn set_tray_colors(
    app: AppHandle,
    state: State<'_, AppState>,
    idle_hex: String,
    speaking_hex: String,
) {
    {
        let mut g = tray_colors().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = parse_hex_rgba(&idle_hex) {
            g.idle = c;
        }
        if let Some(c) = parse_hex_rgba(&speaking_hex) {
            g.speaking = c;
        }
    }
    let current = *state.tray_visual.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_icon(Some(build_tray_icon(current)));
    }
}

#[tauri::command]
fn get_audio_devices() -> AudioDevicesDto {
    let d = list_audio_devices();
    AudioDevicesDto {
        inputs: d.inputs,
        outputs: d.outputs,
        default_input: d.default_input,
        default_output: d.default_output,
    }
}

#[tauri::command]
fn update_audio_settings(
    settings: AudioSettingsDto,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let cfg: AudioSettings = settings.into();
    if let Ok(mut la) = state.last_audio.lock() {
        *la = cfg.clone();
    }
    if let Ok(g) = state.p2p_session.lock() {
        if let Some(handle) = g.as_ref() {
            handle.update_audio(cfg.clone());
        }
    }
    send_cmd(&state, ClientCommand::UpdateAudioSettings(cfg))
}

#[tauri::command]
fn play_sfx(kind: String, state: State<'_, AppState>) -> Result<(), String> {
    let sfx = match kind.as_str() {
        "join_self" => SfxKind::JoinSelf,
        "leave_self" => SfxKind::LeaveSelf,
        "peer_join" => SfxKind::PeerJoin,
        "peer_leave" => SfxKind::PeerLeave,
        "mute_on" => SfxKind::MuteOn,
        "mute_off" => SfxKind::MuteOff,
        "deafen_on" => SfxKind::DeafenOn,
        "deafen_off" => SfxKind::DeafenOff,
        "chat_msg" => SfxKind::ChatMsg,
        "alert" => SfxKind::Alert,
        "poke" => SfxKind::Poke,
        _ => return Ok(()),
    };
    send_cmd(&state, ClientCommand::PlaySfx(sfx))
}

#[tauri::command]
fn get_state(state: State<'_, AppState>) -> Result<GuiSnapshot, String> {
    let guard = state.snapshot.lock().unwrap_or_else(|e| e.into_inner());
    Ok(guard.clone())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MicLevelDto {
    mic_level: f32,
    mic_speaking: bool,
}

/// Cheap enough for the settings meter to poll much faster than the full state.
#[tauri::command]
fn get_levels(state: State<'_, AppState>) -> MicLevelDto {
    let s = state.snapshot.lock().unwrap_or_else(|e| e.into_inner());
    MicLevelDto {
        mic_level: s.mic_level,
        mic_speaking: s.mic_speaking,
    }
}

#[tauri::command]
fn get_messages(state: State<'_, AppState>) -> Result<ChatSyncDto, String> {
    let guard = state.messages.lock().unwrap_or_else(|e| e.into_inner());
    Ok(guard.clone())
}

#[tauri::command]
fn connect(
    server: String,
    nick: String,
    pinned_fingerprint: Option<String>,
    server_password: Option<String>,
    initial_room_id: Option<u16>,
    initial_room_name: Option<String>,
    initial_room_password: Option<String>,
    muted: bool,
    deafened: bool,
    audio: Option<AudioSettingsDto>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let server_trimmed = server.trim().to_string();
    if server_trimmed.is_empty() {
        return Err("Enter server address (e.g. 127.0.0.1:9988).".into());
    }
    let mut lifecycle = state
        .session_lifecycle
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    ensure_server_connect_allowed(&mut lifecycle)?;

    let identity_path = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("identity.key");

    let audio_settings: AudioSettings = audio.map(Into::into).unwrap_or_default();
    if let Ok(mut la) = state.last_audio.lock() {
        *la = audio_settings.clone();
    }

    let session_id = {
        let mut g = state.next_id.lock().unwrap_or_else(|e| e.into_inner());
        *g += 1;
        *g
    };

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    let (completion_tx, completion_rx) = watch::channel(false);
    lifecycle
        .completions
        .retain(|completion| !*completion.borrow());
    lifecycle.completions.push(completion_rx);

    {
        let mut snap = state.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        let keep_logs = snap.logs.clone();
        *snap = GuiSnapshot {
            session_id,
            muted,
            deafened,
            logs: keep_logs,
            ..Default::default()
        };
    }
    {
        let mut msgs = state.messages.lock().unwrap_or_else(|e| e.into_inner());
        msgs.server_messages.clear();
        msgs.channel_messages.clear();
        msgs.chat_version += 1;
        let ver = msgs.chat_version;
        drop(msgs);
        let mut snap = state.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        snap.chat_version = ver;
    }

    {
        let mut slot_guard = state.session.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = slot_guard.take() {
            let _ = old.tx.send(ClientCommand::Disconnect);
        }
        *slot_guard = Some(SessionSlot {
            id: session_id,
            tx: cmd_tx,
        });
    }

    let snap_ref = Arc::clone(&state.snapshot);
    let msg_ref = Arc::clone(&state.messages);
    let seq_ref = Arc::clone(&state.next_log_seq);
    let session_ref = Arc::clone(&state.session);
    let tray_ref = Arc::clone(&state.tray_visual);
    let screen_frame_ref = Arc::clone(&state.latest_screen_frame);
    let app_for_ev = app.clone();

    tauri::async_runtime::spawn(async move {
        while let Some(ev) = event_rx.recv().await {
            let is_disconnected = matches!(ev, ClientEvent::Disconnected { .. });

            match ev {
                ClientEvent::Connected {
                    server_addr,
                    server_name,
                    server_info,
                    max_clients,
                    fingerprint,
                    user_id,
                    identity_id,
                    nick,
                    room_id,
                    channels,
                    users,
                    groups,
                    server_history,
                    channel_history,
                    screen_share,
                } => {
                    let ver = {
                        let mut m = msg_ref.lock().unwrap_or_else(|e| e.into_inner());
                        m.server_messages = server_history;
                        m.channel_messages = channel_history;
                        m.chat_version += 1;
                        m.chat_version
                    };
                    let visual = {
                        let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                        if s.session_id == session_id {
                            let am_admin = users.iter().any(|u| u.user_id == user_id && u.is_admin);
                            s.connected = true;
                            s.link_stats = None;
                            s.server_stats = None;
                            s.server_addr = server_addr.clone();
                            s.server_name = server_name;
                            s.server_info = server_info;
                            s.max_clients = max_clients;
                            s.screen_share = screen_share;
                            s.fingerprint = fingerprint;
                            s.user_id = user_id;
                            s.identity_id = identity_id;
                            s.nick = nick.clone();
                            s.is_admin = am_admin;
                            s.room_id = room_id;
                            s.channels = channels;
                            s.users = users;
                            s.groups = groups;
                            s.chat_version = ver;
                            s.last_error = None;
                            push_log(
                                &mut s,
                                &seq_ref,
                                "ok",
                                format!("Connected to {server_addr} as {nick}."),
                            );
                            Some(compute_tray_visual(true, s.muted, s.deafened, false))
                        } else {
                            None
                        }
                    };
                    if let Some(v) = visual {
                        update_tray_visual(&app_for_ev, &tray_ref, v);
                    }
                }
                ClientEvent::Poked {
                    from_user_id,
                    from_nick,
                    message,
                } => {
                    let s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        let _ = app_for_ev.emit(
                            "squadtalk://poked",
                            serde_json::json!({
                                "from_user_id": from_user_id,
                                "from_nick": from_nick,
                                "message": message
                            }),
                        );
                    }
                    drop(s);
                }
                ClientEvent::StateUpdated {
                    channels,
                    users,
                    groups,
                    server_name,
                    max_clients,
                    screen_share,
                } => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        let my_id = s.user_id;
                        s.is_admin = users.iter().any(|u| u.user_id == my_id && u.is_admin);
                        s.channels = channels;
                        s.users = users;
                        s.groups = groups;
                        if let Some(server_name) = server_name {
                            s.server_name = server_name;
                        }
                        if let Some(max_clients) = max_clients {
                            s.max_clients = max_clients;
                        }
                        if let Some(screen_share) = screen_share {
                            s.screen_share = screen_share;
                        }
                    }
                }
                ClientEvent::JoinedRoom { room_id, history } => {
                    screen_frame_ref
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clear();
                    let ver = {
                        let mut m = msg_ref.lock().unwrap_or_else(|e| e.into_inner());
                        m.channel_messages = history;
                        m.chat_version += 1;
                        m.chat_version
                    };
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.room_id = room_id;
                        s.peer_levels.clear();
                        s.chat_version = ver;
                        let ch_name = s
                            .channels
                            .iter()
                            .find(|c| c.id == room_id)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| format!("Channel {room_id}"));
                        push_log(
                            &mut s,
                            &seq_ref,
                            "ok",
                            format!("Moved to channel: {ch_name}."),
                        );
                    }
                }
                ClientEvent::ChatMessage(chat) => {
                    let ver = {
                        let mut m = msg_ref.lock().unwrap_or_else(|e| e.into_inner());
                        let list = match chat.scope {
                            ChatScope::Server => &mut m.server_messages,
                            ChatScope::Channel => &mut m.channel_messages,
                        };
                        if let Some(existing) =
                            list.iter_mut().find(|message| message.id == chat.id)
                        {
                            *existing = chat;
                        } else {
                            list.push(chat);
                        }
                        if list.len() > MAX_LOCAL_CHAT {
                            let drop_n = list.len() - MAX_LOCAL_CHAT;
                            list.drain(0..drop_n);
                        }
                        m.chat_version += 1;
                        m.chat_version
                    };
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.chat_version = ver;
                    }
                }
                ClientEvent::Notice(text) => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        push_log(&mut s, &seq_ref, "info", text);
                    }
                }
                ClientEvent::Quality {
                    rtt_ms,
                    packet_loss_pct,
                } => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.rtt_ms = rtt_ms;
                        s.packet_loss_pct = packet_loss_pct;
                    }
                }
                ClientEvent::Stats {
                    link,
                    server_supported,
                } => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.link_stats = Some(link);
                        s.server_stats_supported = server_supported;
                    }
                }
                ClientEvent::ServerStats(stats) => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.server_stats = Some(stats);
                    }
                }
                ClientEvent::AdminConfirmed {
                    expires_at_ms,
                    operation,
                } => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.admin_confirm_expires_at_ms = expires_at_ms;
                        s.admin_confirm_operation = operation.clone();
                        s.admin_confirm_seq += 1;
                        push_log(
                            &mut s,
                            &seq_ref,
                            "info",
                            format!("Admin session confirmed for: {operation}"),
                        );
                    }
                }
                ClientEvent::ServerUpdate {
                    current_version,
                    latest_version,
                    has_update,
                    installed,
                    message,
                } => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.server_update_current = current_version;
                        s.server_update_latest = latest_version;
                        s.server_update_available = has_update;
                        s.server_update_installed = installed;
                        s.server_update_message = message.clone();
                        push_log(&mut s, &seq_ref, "info", message);
                    }
                }
                ClientEvent::AudioLevels {
                    mic_level,
                    mic_speaking,
                    peers,
                } => {
                    let visual = {
                        let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                        if s.session_id == session_id {
                            s.mic_level = mic_level;
                            s.mic_speaking = mic_speaking;
                            s.peer_levels = peers
                                .into_iter()
                                .map(|p| PeerLevelDto {
                                    sender_id: p.sender_id,
                                    speaking: p.speaking,
                                    level: p.level,
                                    gain: p.gain,
                                })
                                .collect();
                            Some(compute_tray_visual(
                                s.connected,
                                s.muted,
                                s.deafened,
                                mic_speaking,
                            ))
                        } else {
                            None
                        }
                    };
                    // Levels arrive every 20 ms; only touch the tray when its state changes.
                    if let Some(v) = visual {
                        let shown = *tray_ref.lock().unwrap_or_else(|e| e.into_inner());
                        if shown != v {
                            update_tray_visual(&app_for_ev, &tray_ref, v);
                        }
                    }
                }
                ClientEvent::Error(message) => {
                    let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                    if s.session_id == session_id {
                        s.last_error = Some(message.clone());
                        push_log(&mut s, &seq_ref, "err", message);
                    }
                }
                ClientEvent::AudioStateChanged { muted, deafened } => {
                    let _ = app_for_ev.emit(
                        "squad:audio-state",
                        serde_json::json!({ "muted": muted, "deafened": deafened }),
                    );
                }
                ClientEvent::Disconnected { reason, lost } => {
                    screen_frame_ref
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clear();
                    {
                        let mut s = snap_ref.lock().unwrap_or_else(|e| e.into_inner());
                        if s.session_id == session_id {
                            s.connected = false;
                            s.connection_lost = lost;
                            s.is_admin = false;
                            s.channels.clear();
                            s.users.clear();
                            s.peer_levels.clear();
                            s.mic_level = 0.0;
                            s.mic_speaking = false;
                            push_log(&mut s, &seq_ref, "info", reason);
                        }
                    }
                    update_tray_visual(&app_for_ev, &tray_ref, TrayVisual::Offline);
                }
                ClientEvent::ScreenShareStarted {
                    share_id,
                    sender_id,
                    sender_nick,
                    room_id,
                    has_app_audio,
                } => {
                    let _ = app_for_ev.emit(
                        "squad:screen-share-started",
                        serde_json::json!({
                            "shareId": share_id,
                            "senderId": sender_id,
                            "senderNick": sender_nick,
                            "roomId": room_id,
                            "hasAppAudio": has_app_audio,
                        }),
                    );
                }
                ClientEvent::ScreenFrame {
                    share_id,
                    sender_id,
                    room_id,
                    sequence,
                    mime,
                    width,
                    height,
                    data_base64,
                    has_app_audio,
                } => {
                    let _ = app_for_ev.emit(
                        "squad:screen-frame",
                        serde_json::json!({
                            "shareId": share_id,
                            "senderId": sender_id,
                            "roomId": room_id,
                            "sequence": sequence,
                            "mime": mime,
                            "width": width,
                            "height": height,
                            "dataBase64": data_base64,
                            "hasAppAudio": has_app_audio,
                        }),
                    );
                }
                ClientEvent::ScreenVideoFrame {
                    share_id,
                    sender_id,
                    sequence,
                    width,
                    height,
                    codec,
                    payload,
                } => {
                    {
                        let mut q = screen_frame_ref.lock().unwrap_or_else(|e| e.into_inner());
                        let slot = ScreenFrameSlot {
                            share_id,
                            sender_id,
                            sequence,
                            width,
                            height,
                            codec,
                            payload,
                        };
                        if codec != protocol::SCREEN_CODEC_H264_DELTA {
                            q.clear();
                            q.push_back(slot);
                        } else if q.len() < 12 {
                            q.push_back(slot);
                        }
                    }
                    let _ = app_for_ev.emit(
                        "squad:screen-frame-ready",
                        serde_json::json!({
                            "shareId": share_id,
                            "senderId": sender_id,
                            "sequence": sequence,
                            "width": width,
                            "height": height,
                            "codec": codec,
                        }),
                    );
                }
                ClientEvent::ScreenAudioFrame {
                    share_id,
                    sender_id,
                    room_id,
                    sequence,
                    sample_rate,
                    pcm_s16le_base64,
                } => {
                    let _ = app_for_ev.emit(
                        "squad:screen-audio-frame",
                        serde_json::json!({
                            "shareId": share_id,
                            "senderId": sender_id,
                            "roomId": room_id,
                            "sequence": sequence,
                            "sampleRate": sample_rate,
                            "pcmS16leBase64": pcm_s16le_base64,
                        }),
                    );
                }
                ClientEvent::ScreenShareStopped {
                    share_id,
                    sender_id,
                    room_id,
                } => {
                    let _ = app_for_ev.emit(
                        "squad:screen-share-stopped",
                        serde_json::json!({
                            "shareId": share_id,
                            "senderId": sender_id,
                            "roomId": room_id,
                        }),
                    );
                }
            }

            if is_disconnected {
                let mut guard = session_ref.lock().unwrap_or_else(|e| e.into_inner());
                if guard.as_ref().map(|s| s.id) == Some(session_id) {
                    guard.take();
                }
                break;
            }
        }
    });

    let err_tx = event_tx.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        match rt {
            Ok(runtime) => {
                let res = runtime.block_on(run_voice_session(
                    ClientConfig {
                        server_addr: server_trimmed,
                        nick,
                        identity_path,
                        pinned_fingerprint,
                        server_password,
                        initial_room_id,
                        initial_room_name,
                        initial_room_password,
                        initial_muted: muted,
                        initial_deafened: deafened,
                        audio: audio_settings,
                    },
                    cmd_rx,
                    event_tx,
                ));
                if let Err(err) = res {
                    let msg = err.to_string();
                    let _ = err_tx.send(ClientEvent::Error(msg.clone()));
                    let _ = err_tx.send(ClientEvent::Disconnected {
                        reason: msg,
                        lost: false,
                    });
                }
            }
            Err(err) => {
                let msg = format!("Audio startup error: {err}");
                let _ = err_tx.send(ClientEvent::Error(msg.clone()));
                let _ = err_tx.send(ClientEvent::Disconnected {
                    reason: msg,
                    lost: false,
                });
            }
        }
        let _ = completion_tx.send(true);
    });

    Ok(())
}

#[tauri::command]
fn disconnect(state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::Disconnect)
}

fn spawn_local_mic_loopback(stop: Arc<std::sync::atomic::AtomicBool>) {
    std::thread::spawn(move || {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use cpal::SampleFormat;
        use std::collections::VecDeque;
        use std::sync::atomic::Ordering;

        let host = cpal::default_host();
        let (Some(in_dev), Some(out_dev)) =
            (host.default_input_device(), host.default_output_device())
        else {
            eprintln!("[MIC-TEST] Brak domyslnego mikrofonu lub glosnikow");
            return;
        };

        let in_cfg = match in_dev.default_input_config() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[MIC-TEST] default_input_config err: {e}");
                return;
            }
        };
        let out_cfg = match out_dev.default_output_config() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[MIC-TEST] default_output_config err: {e}");
                return;
            }
        };

        eprintln!(
            "[MIC-TEST] Start: IN={:?} {}Hz {}ch {:?} | OUT={:?} {}Hz {}ch {:?}",
            in_dev.name().unwrap_or_default(),
            in_cfg.sample_rate().0,
            in_cfg.channels(),
            in_cfg.sample_format(),
            out_dev.name().unwrap_or_default(),
            out_cfg.sample_rate().0,
            out_cfg.channels(),
            out_cfg.sample_format()
        );

        let q: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(48000)));
        let in_ch = in_cfg.channels() as usize;
        let out_ch = out_cfg.channels() as usize;
        let in_fmt = in_cfg.sample_format();
        let out_fmt = out_cfg.sample_format();

        let q_in = q.clone();
        let in_stream = match in_fmt {
            SampleFormat::F32 => in_dev.build_input_stream(
                &in_cfg.into(),
                move |data: &[f32], _| {
                    if let Ok(mut buf) = q_in.lock() {
                        if buf.len() > 24000 {
                            let n = buf.len() - 4800;
                            buf.drain(..n);
                        }
                        for frame in data.chunks(in_ch.max(1)) {
                            buf.push_back(frame[0]);
                        }
                    }
                },
                |err| eprintln!("[MIC-TEST] in err: {err}"),
                None,
            ),
            SampleFormat::I16 => in_dev.build_input_stream(
                &in_cfg.into(),
                move |data: &[i16], _| {
                    if let Ok(mut buf) = q_in.lock() {
                        if buf.len() > 24000 {
                            let n = buf.len() - 4800;
                            buf.drain(..n);
                        }
                        for frame in data.chunks(in_ch.max(1)) {
                            buf.push_back(frame[0] as f32 / 32768.0);
                        }
                    }
                },
                |err| eprintln!("[MIC-TEST] in err: {err}"),
                None,
            ),
            other => {
                eprintln!("[MIC-TEST] Nieobslugiwany format IN: {other:?}");
                return;
            }
        };

        let q_out = q.clone();
        let out_stream = match out_fmt {
            SampleFormat::F32 => out_dev.build_output_stream(
                &out_cfg.into(),
                move |data: &mut [f32], _| {
                    if let Ok(mut buf) = q_out.lock() {
                        for frame in data.chunks_mut(out_ch.max(1)) {
                            let s = buf.pop_front().unwrap_or(0.0);
                            for ch in frame.iter_mut() {
                                *ch = s;
                            }
                        }
                    }
                },
                |err| eprintln!("[MIC-TEST] out err: {err}"),
                None,
            ),
            SampleFormat::I16 => out_dev.build_output_stream(
                &out_cfg.into(),
                move |data: &mut [i16], _| {
                    if let Ok(mut buf) = q_out.lock() {
                        for frame in data.chunks_mut(out_ch.max(1)) {
                            let s =
                                (buf.pop_front().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0) as i16;
                            for ch in frame.iter_mut() {
                                *ch = s;
                            }
                        }
                    }
                },
                |err| eprintln!("[MIC-TEST] out err: {err}"),
                None,
            ),
            other => {
                eprintln!("[MIC-TEST] Nieobslugiwany format OUT: {other:?}");
                return;
            }
        };

        let ins = match in_stream {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[MIC-TEST] build_input_stream err: {e}");
                return;
            }
        };
        let outs = match out_stream {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[MIC-TEST] build_output_stream err: {e}");
                return;
            }
        };

        if let Err(e) = ins.play() {
            eprintln!("[MIC-TEST] ins.play err: {e}");
            return;
        }
        if let Err(e) = outs.play() {
            eprintln!("[MIC-TEST] outs.play err: {e}");
            return;
        }

        eprintln!("[MIC-TEST] Loopback aktywny");
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        eprintln!("[MIC-TEST] Loopback zatrzymany");
    });
}

#[tauri::command]
fn set_mic_test(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    let is_connected = state.snapshot.lock().map(|s| s.connected).unwrap_or(false);
    eprintln!("[MIC-TEST] invoke set_mic_test(enabled={enabled}, connected={is_connected})");
    if is_connected && send_cmd(&state, ClientCommand::SetMicTest(enabled)).is_ok() {
        eprintln!("[MIC-TEST] wyslano do aktywnej sesji client-core");
        return Ok(());
    }
    eprintln!("[MIC-TEST] tryb offline -> uruchamiam/zatrzymuje lokalny loopback");
    // Tryb offline: uruchom / zatrzymaj lokalny loopback cpal
    if let Ok(mut slot) = state.local_mic_test.lock() {
        if let Some(old_stop) = slot.take() {
            old_stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if enabled {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            spawn_local_mic_loopback(stop.clone());
            *slot = Some(stop);
        }
    }
    Ok(())
}

#[tauri::command]
fn claim_admin(token: String, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::ClaimAdmin { token })
}

#[tauri::command]
fn confirm_admin(
    token: String,
    operation: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(&state, ClientCommand::ConfirmAdmin { token, operation })
}

#[tauri::command]
fn set_user_role(
    target_user_id: u32,
    role: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let role = match role.as_str() {
        "moderator" => ServerRole::Moderator,
        "administrator" => ServerRole::Administrator,
        "owner" => ServerRole::Owner,
        _ => ServerRole::User,
    };
    send_cmd(
        &state,
        ClientCommand::SetUserRole {
            target_user_id,
            role,
        },
    )
}

#[tauri::command]
fn save_group(group: ServerGroup, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::SaveGroup { group })
}

#[tauri::command]
fn delete_group(group_id: String, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::DeleteGroup { group_id })
}

#[tauri::command]
fn set_user_groups(
    target_user_id: u32,
    group_ids: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SetUserGroups {
            target_user_id,
            group_ids,
        },
    )
}

#[tauri::command]
fn set_channel_groups(
    room_id: u16,
    group_ids: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SetChannelGroups { room_id, group_ids },
    )
}

#[tauri::command]
fn rotate_admin_token(state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::RotateAdminToken)
}

#[tauri::command]
fn check_server_update(state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::CheckServerUpdate)
}

#[tauri::command]
fn apply_server_update(state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::ApplyServerUpdate)
}

#[tauri::command]
fn set_mute(muted: bool, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let visual = {
        let mut s = state.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        s.muted = muted;
        compute_tray_visual(s.connected, s.muted, s.deafened, s.mic_speaking)
    };
    update_tray_visual(&app, &state.tray_visual, visual);
    send_cmd(&state, ClientCommand::SetMute(muted))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProcessUsageDto {
    cpu_pct: Option<f32>,
    memory_bytes: u64,
}

/// Polled by the performance panel while it is open; connection and server
/// numbers arrive later through the snapshot.
#[tauri::command]
async fn request_performance(
    include_server: bool,
    state: State<'_, AppState>,
) -> Result<ProcessUsageDto, String> {
    // Not being connected is fine: the local process is still measured.
    let _ = send_cmd(&state, ClientCommand::RequestStats { include_server });
    let usage = state
        .process_monitor
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sample();
    Ok(ProcessUsageDto {
        cpu_pct: usage.cpu_pct,
        memory_bytes: usage.memory_bytes,
    })
}

#[tauri::command]
fn set_deafen(deafened: bool, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let visual = {
        let mut s = state.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        s.deafened = deafened;
        compute_tray_visual(s.connected, s.muted, s.deafened, s.mic_speaking)
    };
    update_tray_visual(&app, &state.tray_visual, visual);
    send_cmd(&state, ClientCommand::SetDeafen(deafened))
}

#[tauri::command]
fn switch_room(
    room_id: u16,
    password: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SwitchRoom {
            room_id,
            password,
            invite_code: None,
        },
    )
}

#[tauri::command]
fn create_channel(
    name: String,
    desc: String,
    password: Option<String>,
    max_users: u16,
    min_role: String,
    parent_id: Option<u16>,
    permissions: ChannelPermissions,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let min_role = match min_role.as_str() {
        "moderator" => ServerRole::Moderator,
        "administrator" => ServerRole::Administrator,
        "owner" => ServerRole::Owner,
        _ => ServerRole::User,
    };
    send_cmd(
        &state,
        ClientCommand::CreateChannel {
            name,
            desc,
            password,
            max_users,
            min_role,
            parent_id,
            permissions,
        },
    )
}

#[tauri::command]
fn delete_channel(room_id: u16, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::DeleteChannel { room_id })
}

#[tauri::command]
fn update_channel_permissions(
    room_id: u16,
    can_join: bool,
    can_speak: bool,
    can_chat: bool,
    can_mute: bool,
    can_move: bool,
    can_manage: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::UpdateChannelPermissions {
            room_id,
            permissions: ChannelPermissions {
                can_join,
                can_speak,
                can_chat,
                can_mute,
                can_move,
                can_manage,
            },
        },
    )
}

#[tauri::command]
fn update_channel(
    room_id: u16,
    name: String,
    desc: String,
    password: Option<String>,
    max_users: u16,
    min_role: String,
    parent_id: Option<u16>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let min_role = match min_role.as_str() {
        "moderator" => ServerRole::Moderator,
        "administrator" => ServerRole::Administrator,
        "owner" => ServerRole::Owner,
        _ => ServerRole::User,
    };
    send_cmd(
        &state,
        ClientCommand::UpdateChannel {
            room_id,
            name,
            desc,
            password,
            max_users,
            min_role,
            parent_id,
        },
    )
}

#[tauri::command]
fn update_server_settings(
    name: String,
    max_clients: u32,
    screen_share: Option<protocol::ScreenShareSettings>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::UpdateServerSettings {
            name,
            max_clients,
            screen_share,
        },
    )
}

#[tauri::command]
fn list_screen_audio_sources() -> Vec<ScreenAudioSource> {
    core_list_screen_audio_sources()
}

#[tauri::command]
fn list_screen_capture_sources() -> Vec<ScreenCaptureSource> {
    core_list_screen_capture_sources()
}

#[tauri::command]
fn start_native_screen_share(
    share_id: u64,
    source_kind: String,
    source_handle: i64,
    max_width: u32,
    max_height: u32,
    fps: u32,
    bitrate_bps: u32,
    audio_mode: Option<String>,
    target_pid: Option<u32>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mode =
        ScreenAudioCaptureMode::from_parts(audio_mode.as_deref().unwrap_or("none"), target_pid);
    send_cmd(
        &state,
        ClientCommand::StartNativeScreenShare {
            share_id,
            source_kind,
            source_handle,
            max_width: max_width.clamp(640, 7680),
            max_height: max_height.clamp(360, 4320),
            fps: fps.clamp(1, 120),
            bitrate_bps: bitrate_bps.clamp(500_000, 100_000_000),
            audio_mode: mode,
        },
    )
}

#[tauri::command]
fn request_screen_keyframe(target_user_id: u32, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::RequestScreenKeyframe(target_user_id))
}

#[tauri::command]
fn start_screen_share(
    share_id: u64,
    audio_mode: Option<String>,
    target_pid: Option<u32>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let mode =
        ScreenAudioCaptureMode::from_parts(audio_mode.as_deref().unwrap_or("none"), target_pid);
    send_cmd(
        &state,
        ClientCommand::StartScreenShare {
            share_id,
            audio_mode: mode,
        },
    )
}

#[tauri::command]
fn send_screen_frame_bin(
    request: tauri::ipc::Request<'_>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(raw) => raw.as_slice(),
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("Expected binary screen frame payload".into());
        }
    };
    if bytes.len() <= 17 {
        return Err("Screen frame payload too short".into());
    }
    let share_id = u64::from_be_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]);
    let sequence = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let width = u16::from_be_bytes([bytes[12], bytes[13]]);
    let height = u16::from_be_bytes([bytes[14], bytes[15]]);
    let codec = bytes[16];
    let payload = bytes[17..].to_vec();
    if payload.len() > protocol::MAX_SCREEN_FRAME_BYTES {
        return Err("Screen frame exceeds the server packet limit".into());
    }
    send_cmd(
        &state,
        ClientCommand::SendScreenVideo {
            share_id,
            sequence,
            width,
            height,
            codec,
            payload,
        },
    )
}

#[tauri::command]
fn take_screen_frame(state: State<'_, AppState>) -> tauri::ipc::Response {
    let slot = state
        .latest_screen_frame
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop_front();
    let Some(frame) = slot else {
        return tauri::ipc::Response::new(Vec::new());
    };
    let mut out = Vec::with_capacity(21 + frame.payload.len());
    out.extend_from_slice(&frame.share_id.to_be_bytes());
    out.extend_from_slice(&frame.sender_id.to_be_bytes());
    out.extend_from_slice(&frame.sequence.to_be_bytes());
    out.extend_from_slice(&frame.width.to_be_bytes());
    out.extend_from_slice(&frame.height.to_be_bytes());
    out.push(frame.codec);
    out.extend_from_slice(&frame.payload);
    tauri::ipc::Response::new(out)
}

#[tauri::command]
fn watch_screen_share(sender_id: Option<u32>, state: State<'_, AppState>) -> Result<(), String> {
    if sender_id.is_none() {
        state
            .latest_screen_frame
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
    send_cmd(&state, ClientCommand::WatchScreenShare(sender_id))
}

#[tauri::command]
fn set_screen_audio_gain(gain: f32, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::SetScreenAudioGain(gain))
}

#[tauri::command]
fn send_screen_frame(
    share_id: u64,
    sequence: u32,
    mime: String,
    width: u32,
    height: u32,
    data_base64: String,
    has_app_audio: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if data_base64.len() > protocol::MAX_CONTROL_FRAME {
        return Err("Screen frame exceeds the server packet limit".into());
    }
    send_cmd(
        &state,
        ClientCommand::SendScreenFrame {
            share_id,
            sequence,
            mime,
            width,
            height,
            data_base64,
            has_app_audio,
        },
    )
}

#[tauri::command]
fn send_screen_audio_frame(
    share_id: u64,
    sequence: u32,
    sample_rate: u32,
    pcm_s16le_base64: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SendScreenAudioFrame {
            share_id,
            sequence,
            sample_rate,
            pcm_s16le_base64,
        },
    )
}

#[tauri::command]
fn stop_screen_share(share_id: u64, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::StopScreenShare { share_id })
}

#[tauri::command]
fn kick_user(
    target_user_id: u32,
    reason: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::KickUser {
            target_user_id,
            reason,
        },
    )
}

#[tauri::command]
fn ban_user(
    target_user_id: u32,
    reason: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::BanUser {
            target_user_id,
            reason,
        },
    )
}

#[tauri::command]
fn unban_identity(identity_id: String, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::UnbanIdentity { identity_id })
}

#[tauri::command]
fn warn_user(
    target_user_id: u32,
    reason: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::WarnUser {
            target_user_id,
            reason,
        },
    )
}

#[tauri::command]
fn timeout_user(
    target_user_id: u32,
    duration_secs: u32,
    reason: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::TimeoutUser {
            target_user_id,
            duration_secs,
            reason,
        },
    )
}

#[tauri::command]
fn set_user_muted(
    target_user_id: u32,
    muted: bool,
    reason: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SetUserMuted {
            target_user_id,
            muted,
            reason,
        },
    )
}

#[tauri::command]
fn set_user_deafened(
    target_user_id: u32,
    deafened: bool,
    reason: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SetUserDeafened {
            target_user_id,
            deafened,
            reason,
        },
    )
}

#[tauri::command]
fn move_user(target_user_id: u32, room_id: u16, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::MoveUser {
            target_user_id,
            room_id,
        },
    )
}

#[tauri::command]
fn play_soundboard(
    path: String,
    gain: Option<f32>,
    monitor: Option<bool>,
    state: State<AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::PlaySoundboard {
            path,
            gain: gain.unwrap_or(0.8),
            monitor: monitor.unwrap_or(true),
        },
    )
}
#[tauri::command]
fn create_p2p_invite(
    host_addr: Option<String>,
    room_name: String,
    has_password: bool,
) -> Result<String, String> {
    let provided = host_addr.unwrap_or_default();
    let addr = provided.trim();
    let resolved_addr = if addr.is_empty() {
        let sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
        let port = sock.local_addr().map_err(|e| e.to_string())?.port();
        let local_ip = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| {
                s.connect("8.8.8.8:80")?;
                s.local_addr()
            })
            .map(|a| a.ip())
            .unwrap_or_else(|_| std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
        format!("{local_ip}:{port}")
    } else {
        addr.to_string()
    };
    let invite = protocol::p2p::P2pInvite {
        host_addr: resolved_addr,
        host_pub_hex: String::new(),
        room_name: if room_name.trim().is_empty() {
            "SquadTalk P2P".to_string()
        } else {
            room_name.trim().to_string()
        },
        has_password,
    };
    client_core::p2p::encode_invite_code(&invite).map_err(|e| e.to_string())
}

#[tauri::command]
fn decode_p2p_invite(code: String) -> Result<protocol::p2p::P2pInvite, String> {
    client_core::p2p::decode_invite_code(&code).ok_or_else(|| "Invalid P2P Invite Code".to_string())
}

#[derive(serde::Serialize)]
struct P2pStatusDto {
    active: bool,
    room_code: String,
    transport: String,
    peer_addr: Option<String>,
    sas_code: Option<String>,
    peer_nick: Option<String>,
}

fn gen_p2p_room_code() -> String {
    let chars: Vec<char> = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789".chars().collect();
    let seed = std::collections::hash_map::RandomState::new();
    use std::hash::{BuildHasher, Hasher};
    let mut h = seed.build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    let v = h.finish();
    let mut code = String::with_capacity(9);
    for i in 0..8 {
        if i == 4 {
            code.push('-');
        }
        let idx = ((v >> (i * 5)) as usize) % chars.len();
        code.push(chars[idx]);
    }
    code
}

#[tauri::command]
async fn p2p_start_host(
    state: tauri::State<'_, AppState>,
    relay_addr: String,
    room_name: String,
    has_password: bool,
    nick: Option<String>,
) -> Result<String, String> {
    let _start_guard = begin_p2p_start(&state.session_lifecycle)?;
    let addr_s = if relay_addr.trim().is_empty() {
        DEFAULT_RELAY_ADDR
    } else {
        relay_addr.trim()
    };
    let relay_sa = resolve_relay_addr(addr_s)?;
    let code = gen_p2p_room_code();
    let rname = if room_name.trim().is_empty() {
        "SquadTalk P2P".to_string()
    } else {
        room_name.trim().to_string()
    };

    let session = client_core::p2p::P2pSession::bind(relay_sa, code.clone())
        .await
        .map_err(|e| e.to_string())?;
    let handle = client_core::p2p::spawn_p2p_session(
        session,
        true,
        rname,
        has_password,
        nick.unwrap_or_default(),
    );
    state
        .session_lifecycle
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .p2p_completions
        .push(handle.completion());
    if let Ok(la) = state.last_audio.lock() {
        handle.update_audio(la.clone());
    }

    let mut g = state.p2p_session.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = g.take() {
        old.stop();
    }
    *g = Some(handle);
    Ok(code)
}

#[tauri::command]
async fn p2p_join_room(
    state: tauri::State<'_, AppState>,
    relay_addr: String,
    room_code: String,
    nick: Option<String>,
) -> Result<String, String> {
    let _start_guard = begin_p2p_start(&state.session_lifecycle)?;
    let addr_s = if relay_addr.trim().is_empty() {
        DEFAULT_RELAY_ADDR
    } else {
        relay_addr.trim()
    };
    let relay_sa = resolve_relay_addr(addr_s)?;
    let code = protocol::relay::normalize_code(&room_code);
    if code.is_empty() {
        return Err("Invalid or missing room code (expected XXXX-XXXX)".into());
    }

    let session = client_core::p2p::P2pSession::bind(relay_sa, code.clone())
        .await
        .map_err(|e| e.to_string())?;
    let handle = client_core::p2p::spawn_p2p_session(
        session,
        false,
        String::new(),
        false,
        nick.unwrap_or_default(),
    );
    state
        .session_lifecycle
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .p2p_completions
        .push(handle.completion());
    if let Ok(la) = state.last_audio.lock() {
        handle.update_audio(la.clone());
    }

    let mut g = state.p2p_session.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = g.take() {
        old.stop();
    }
    *g = Some(handle);
    Ok(code)
}

#[tauri::command]
fn p2p_status(state: tauri::State<'_, AppState>) -> P2pStatusDto {
    if let Ok(mut g) = state.p2p_session.lock() {
        if g.as_ref().is_some_and(|handle| handle.is_finished()) {
            g.take();
        }
        if let Some(h) = g.as_ref() {
            let st = h.snapshot();
            let tr = match st.transport {
                client_core::p2p::PeerTransport::Direct => "direct",
                client_core::p2p::PeerTransport::Relay => "relay",
                client_core::p2p::PeerTransport::Punching => "punching",
            };
            return P2pStatusDto {
                active: true,
                room_code: st.room_code,
                transport: tr.to_string(),
                peer_addr: st.peer_addr.map(|a| a.to_string()),
                sas_code: st.sas_code,
                peer_nick: st.peer_nick,
            };
        }
    }
    P2pStatusDto {
        active: false,
        room_code: String::new(),
        transport: "idle".to_string(),
        peer_addr: None,
        sas_code: None,
        peer_nick: None,
    }
}

#[tauri::command]
fn p2p_leave(state: tauri::State<'_, AppState>) -> Result<(), String> {
    let lifecycle = state
        .session_lifecycle
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if lifecycle.p2p_starting {
        return Err(ns(
            "connection.p2pStarting",
            "Wait for the P2P connection to finish starting.",
        ));
    }
    let mut g = state.p2p_session.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = g.take() {
        old.stop();
    }
    Ok(())
}

#[tauri::command]
fn relay_register_room(
    relay_addr: String,
    room_name: String,
    has_password: bool,
) -> Result<String, String> {
    use protocol::relay::{decode_relay_msg, encode_relay_msg, RelayMsg};

    let addr = if relay_addr.trim().is_empty() {
        DEFAULT_RELAY_ADDR
    } else {
        relay_addr.trim()
    };
    let relay_sa = resolve_relay_addr(addr)?;
    let chars: Vec<char> = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789".chars().collect();
    let seed = std::collections::hash_map::RandomState::new();
    use std::hash::{BuildHasher, Hasher};
    let mut h = seed.build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    let v = h.finish();
    let mut code = String::with_capacity(9);
    for i in 0..8 {
        if i == 4 {
            code.push('-');
        }
        let idx = ((v >> (i * 5)) as usize) % chars.len();
        code.push(chars[idx]);
    }

    let sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_write_timeout(Some(std::time::Duration::from_secs(3)))
        .ok();
    sock.set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .ok();
    let pkt = encode_relay_msg(&RelayMsg::Register {
        room_code: code.clone(),
        room_name: if room_name.trim().is_empty() {
            "SquadTalk P2P".into()
        } else {
            room_name.trim().into()
        },
        has_password,
    });
    sock.send_to(&pkt, relay_sa).map_err(|e| e.to_string())?;

    let mut buf = [0u8; 4096];
    match sock.recv_from(&mut buf) {
        Ok((n, _)) => match decode_relay_msg(&buf[..n]) {
            Some(RelayMsg::Registered { room_code }) => Ok(room_code),
            Some(RelayMsg::Error(e)) => Err(e),
            _ => Err("Unexpected response from relay server".into()),
        },
        Err(e) => Err(format!("Relay did not respond ({addr}): {e}")),
    }
}

#[tauri::command]
fn relay_join_room(relay_addr: String, room_code: String) -> Result<String, String> {
    use protocol::relay::{decode_relay_msg, encode_relay_msg, normalize_code, RelayMsg};

    let addr = if relay_addr.trim().is_empty() {
        DEFAULT_RELAY_ADDR
    } else {
        relay_addr.trim()
    };
    let relay_sa = resolve_relay_addr(addr)?;
    let code = normalize_code(&room_code);
    if code.is_empty() {
        return Err("Invalid or missing room code (expected XXXX-XXXX)".into());
    }

    let sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_write_timeout(Some(std::time::Duration::from_secs(3)))
        .ok();
    sock.set_read_timeout(Some(std::time::Duration::from_secs(3)))
        .ok();
    sock.send_to(
        &encode_relay_msg(&RelayMsg::Join {
            room_code: code.clone(),
        }),
        relay_sa,
    )
    .map_err(|e| e.to_string())?;

    let mut buf = [0u8; 4096];
    match sock.recv_from(&mut buf) {
        Ok((n, _)) => match decode_relay_msg(&buf[..n]) {
            Some(RelayMsg::PeerCandidate {
                peer_addr,
                room_name,
                has_password,
                ..
            }) => Ok(format!("{room_name}|{peer_addr}|{has_password}")),
            Some(RelayMsg::Error(e)) => Err(e),
            _ => Err("Unexpected response from relay server".into()),
        },
        Err(e) => Err(format!("Relay did not respond ({addr}): {e}")),
    }
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.contains(['\r', '\n', '\0'])
    {
        return Err("Disallowed URL".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(0x08000000)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn pick_wav_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let ps_quote = |s: String| s.replace('\'', "''");
        let audio_label = ps_quote(ns("dialog.audioFiles", "Audio files"));
        let all_label = ps_quote(ns("dialog.allFiles", "All files"));
        let title = ps_quote(ns("dialog.pickAudioTitle", "Choose an audio file"));
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Filter = '{audio_label} (*.mp3;*.wav;*.ogg;*.flac;*.m4a;*.aac)|*.mp3;*.wav;*.ogg;*.flac;*.m4a;*.aac|{all_label} (*.*)|*.*'; $d.Title = '{title}'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::Out.Write($d.FileName) }}"
        );
        // Wymuszamy UTF-8 na wyjściu, żeby polskie znaki w ścieżkach i etykietach nie ulegały uszkodzeniu.
        let script = format!("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; {script}");
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .creation_flags(0x08000000)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() {
            Ok(None)
        } else {
            Ok(Some(path))
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("The native file dialog is currently implemented for Windows only".to_string())
    }
}

#[tauri::command]
fn stop_soundboard(state: State<AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::StopSoundboard)
}

#[tauri::command]
fn set_peer_gain(sender_id: u32, gain: f32, state: State<'_, AppState>) -> Result<(), String> {
    send_cmd(&state, ClientCommand::SetPeerGain { sender_id, gain })
}

#[tauri::command]
fn poke_user(
    target_user_id: u32,
    message: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::PokeUser {
            target_user_id,
            message,
        },
    )
}

#[tauri::command]
fn send_chat(
    scope: ChatScope,
    text: String,
    image_data_url: Option<String>,
    image_name: Option<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    send_cmd(
        &state,
        ClientCommand::SendChat {
            scope,
            text,
            image_data_url,
            image_name,
        },
    )
}

fn toggle_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }
}

/// Przyjmuje od interfejsu tłumaczenia tekstów natywnych (tray, dialogi, tytuły okien)
/// i od razu odświeża już istniejące elementy (menu zasobnika, tooltip, tytuł okna ustawień).
#[tauri::command]
fn set_native_strings(
    strings: std::collections::HashMap<String, String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    {
        let mut g = native_strings().lock().unwrap_or_else(|e| e.into_inner());
        *g = strings;
    }
    let current = *state.tray_visual.lock().unwrap_or_else(|e| e.into_inner());
    update_tray_visual(&app, &state.tray_visual, current);
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.set_title(&ns("window.settingsTitle", "SquadTalk — Settings"));
    }
    Ok(())
}

#[derive(Serialize)]
struct ExternalLocale {
    code: String,
    content: String,
}

/// Wyszukuje dodatkowe pliki językowe (`*.json`) w katalogu `locales/` obok pliku wykonywalnego.
/// Dzięki temu nowy język można dodać bez rekompilacji: wystarczy wrzucić plik `xx.json`.
#[tauri::command]
fn list_external_locales() -> Vec<ExternalLocale> {
    const MAX_LOCALE_BYTES: u64 = 512 * 1024;
    let mut out = Vec::new();
    let dir = match std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("locales")))
    {
        Some(d) => d,
        None => return out,
    };
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return out,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let code = match path.file_stem().and_then(|s| s.to_str()) {
            Some(c) => c.to_string(),
            None => continue,
        };
        let valid_code = (2..=16).contains(&code.len())
            && code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid_code {
            continue;
        }
        if entry
            .metadata()
            .map(|m| m.len() > MAX_LOCALE_BYTES)
            .unwrap_or(true)
        {
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&path) {
            out.push(ExternalLocale { code, content });
        }
    }
    out
}

fn main() {
    #[tauri::command]
    fn open_settings_window(app: tauri::AppHandle) -> Result<(), String> {
        use tauri::Manager;
        if let Some(win) = app.get_webview_window("settings") {
            let _ = win.show();
            let _ = win.set_focus();
            return Ok(());
        }
        tauri::WebviewWindowBuilder::new(
            &app,
            "settings",
            tauri::WebviewUrl::App("settings.html".into()),
        )
        .title(ns("window.settingsTitle", "SquadTalk — Settings"))
        .inner_size(680.0, 560.0)
        .resizable(true)
        .build()
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    tauri::Builder::default()
        .manage(AppState {
            process_monitor: Mutex::new(ProcessMonitor::new(true)),
            p2p_session: Arc::new(Mutex::new(None)),
            last_audio: Mutex::new(AudioSettings::default()),
            local_mic_test: Arc::new(Mutex::new(None)),
            next_id: Mutex::new(0),
            next_log_seq: Arc::new(Mutex::new(0)),
            session: Arc::new(Mutex::new(None)),
            session_lifecycle: Mutex::new(SessionLifecycle::default()),
            snapshot: Arc::new(Mutex::new(GuiSnapshot::default())),
            messages: Arc::new(Mutex::new(ChatSyncDto::default())),
            tray_visual: Arc::new(Mutex::new(TrayVisual::Offline)),
            latest_screen_frame: Arc::new(Mutex::new(std::collections::VecDeque::with_capacity(
                12,
            ))),
        })
        .setup(|app| {
            let show_i = MenuItem::with_id(
                app,
                "show",
                ns("tray.show", "Show / Hide window"),
                true,
                None::<&str>,
            )?;
            let mute_i = MenuItem::with_id(
                app,
                "mute",
                ns("tray.muteOff", "○ Mic Mute: OFF"),
                true,
                None::<&str>,
            )?;
            let deaf_i = MenuItem::with_id(
                app,
                "deafen",
                ns("tray.deafenOff", "○ Away: OFF"),
                true,
                None::<&str>,
            )?;
            let quit_i = MenuItem::with_id(
                app,
                "quit",
                ns("tray.quit", "Quit SquadTalk"),
                true,
                None::<&str>,
            )?;
            app.manage(TrayMenuItems {
                show: show_i.clone(),
                mute: mute_i.clone(),
                deafen: deaf_i.clone(),
                quit: quit_i.clone(),
            });
            let menu = Menu::with_items(app, &[&show_i, &mute_i, &deaf_i, &quit_i])?;

            TrayIconBuilder::with_id(TRAY_ID)
                .icon(build_tray_icon(TrayVisual::Offline))
                .tooltip(tray_tooltip(TrayVisual::Offline, false, false))
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => toggle_main_window(app),
                    "mute" => {
                        let st = app.state::<AppState>();
                        let (next_muted, visual) = {
                            let mut s = st.snapshot.lock().unwrap_or_else(|e| e.into_inner());
                            s.muted = !s.muted;
                            (
                                s.muted,
                                compute_tray_visual(
                                    s.connected,
                                    s.muted,
                                    s.deafened,
                                    s.mic_speaking,
                                ),
                            )
                        };
                        update_tray_visual(app, &st.tray_visual, visual);
                        send_cmd_arc(&st.session, ClientCommand::SetMute(next_muted));
                        send_cmd_arc(
                            &st.session,
                            ClientCommand::PlaySfx(if next_muted {
                                SfxKind::MuteOn
                            } else {
                                SfxKind::MuteOff
                            }),
                        );
                    }
                    "deafen" => {
                        let st = app.state::<AppState>();
                        let (next_deaf, visual) = {
                            let mut s = st.snapshot.lock().unwrap_or_else(|e| e.into_inner());
                            s.deafened = !s.deafened;
                            (
                                s.deafened,
                                compute_tray_visual(
                                    s.connected,
                                    s.muted,
                                    s.deafened,
                                    s.mic_speaking,
                                ),
                            )
                        };
                        update_tray_visual(app, &st.tray_visual, visual);
                        send_cmd_arc(&st.session, ClientCommand::SetDeafen(next_deaf));
                        send_cmd_arc(
                            &st.session,
                            ClientCommand::PlaySfx(if next_deaf {
                                SfxKind::DeafenOn
                            } else {
                                SfxKind::DeafenOff
                            }),
                        );
                    }
                    "quit" => {
                        let st = app.state::<AppState>();
                        send_cmd_arc(&st.session, ClientCommand::Disconnect);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_settings_window,
            set_native_strings,
            list_external_locales,
            updater::check_update,
            updater::apply_update,
            set_tray_colors,
            get_audio_devices,
            update_audio_settings,
            set_mic_test,
            play_sfx,
            get_state,
            get_levels,
            get_messages,
            connect,
            disconnect,
            claim_admin,
            confirm_admin,
            set_user_role,
            save_group,
            delete_group,
            set_user_groups,
            set_channel_groups,
            rotate_admin_token,
            check_server_update,
            request_performance,
            apply_server_update,
            set_mute,
            set_deafen,
            switch_room,
            create_channel,
            delete_channel,
            update_channel_permissions,
            update_channel,
            update_server_settings,
            list_screen_audio_sources,
            list_screen_capture_sources,
            start_native_screen_share,
            request_screen_keyframe,
            start_screen_share,
            send_screen_frame_bin,
            take_screen_frame,
            watch_screen_share,
            set_screen_audio_gain,
            send_screen_frame,
            send_screen_audio_frame,
            stop_screen_share,
            kick_user,
            ban_user,
            unban_identity,
            warn_user,
            timeout_user,
            set_user_muted,
            set_user_deafened,
            move_user,
            set_peer_gain,
            play_soundboard,
            pick_wav_file,
            stop_soundboard,
            create_p2p_invite,
            decode_p2p_invite,
            relay_register_room,
            relay_join_room,
            p2p_start_host,
            p2p_join_room,
            p2p_status,
            p2p_leave,
            open_external_url,
            send_chat,
            poke_user
        ])
        .run(tauri::generate_context!())
        .expect("Error starting SquadTalk");
}
