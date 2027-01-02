function linkifyChatText(rawText) {
    const escaped = String(rawText ?? "")
        .replaceAll("&", "&amp;")
        .replaceAll("<", "&lt;")
        .replaceAll(">", "&gt;")
        .replaceAll('"', "&quot;")
        .replaceAll("'", "&#39;");

    const urlRegex = /\b((?:https?:\/\/|www\.)[^\s<>"']+)/gi;
    return escaped.replace(urlRegex, (match) => {
        const clean = match.replace(/[.,!?;:)\]]+$/, "");
        const tail = match.slice(clean.length);
        const href = clean.startsWith("www.") ? `https://${clean}` : clean;
        return `<a href="${href}" class="chat-link" data-external-url="${href}" target="_blank" rel="noopener noreferrer">${clean}</a>${tail}`;
    });
}

const invoke = window.__TAURI__?.core?.invoke;
const FAV_KEY = "va_favorites_v1";
const AUDIO_KEY = "va_audio_settings_v1";
const PROFILE_KEY = "va_profile_v1";
const FRIENDS_KEY = "va_friends_v1";
const BLOCKED_KEY = "va_blocked_v1";


window.addEventListener("squad:lang-changed", () => {
    state.lastTreeSig = "";
    state.lastDetailSig = "";
    renderTopbar();
    renderFavorites();
    renderTree(true);
    renderDetails(true);
    renderBottom();

    const autoFavorite = state.favorites.find((fav) => fav.autoConnect);
    if (autoFavorite && invoke) {
        els.serverInput.value = autoFavorite.addr;
        els.nickInput.value = autoFavorite.nick || els.nickInput.value;
        if (els.serverPasswordInput) {
            els.serverPasswordInput.value = autoFavorite.password || "";
        }
        if (els.savePasswordChk) {
            els.savePasswordChk.checked = Boolean(autoFavorite.password);
        }
        setTimeout(() => doConnect(autoFavorite.fingerprint || null), 250);
    }
    if (!els.settingsModal.classList.contains("hidden")) syncSettingsUi();
});
const AVATAR_KEY = "va_self_avatar_v1";

function loadSelfAvatar() {
    try {
        const v = localStorage.getItem(AVATAR_KEY) || "";
        return isAllowedImageDataUrl(v) ? v : "";
    } catch {
        return "";
    }
}

function avatarColor(seed) {
    const str = String(seed || "user");
    let hash = 0;
    for (let i = 0; i < str.length; i++) {
        hash = ((hash << 5) - hash + str.charCodeAt(i)) | 0;
    }
    const hue = Math.abs(hash) % 360;
    return `hsl(${hue}, 58%, 42%)`;
}

function applyAvatarElement(el, nick, seed, imageUrl = "") {
    el.innerHTML = "";
    if (imageUrl && isAllowedImageDataUrl(imageUrl)) {
        el.style.background = "transparent";
        const img = document.createElement("img");
        img.className = "avatar-img";
        img.src = imageUrl;
        img.alt = nick || t("user.avatarAlt");
        el.appendChild(img);
    } else {
        el.style.background = avatarColor(seed || nick);
        el.textContent = (nick || "?").slice(0, el.classList.contains("detail-avatar") ? 2 : 1).toUpperCase();
    }
}

function pickSelfAvatar() {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/png,image/jpeg,image/webp";
    input.onchange = () => {
        const file = input.files?.[0];
        if (!file) return;
        const reader = new FileReader();
        reader.onload = () => {
            const img = new Image();
            img.onload = () => {
                const size = 128;
                const canvas = document.createElement("canvas");
                canvas.width = size;
                canvas.height = size;
                const ctx = canvas.getContext("2d");
                const minSide = Math.min(img.width, img.height);
                const sx = (img.width - minSide) / 2;
                const sy = (img.height - minSide) / 2;
                ctx.drawImage(img, sx, sy, minSide, minSide, 0, 0, size, size);
                const dataUrl = canvas.toDataURL("image/jpeg", 0.85);
                localStorage.setItem(AVATAR_KEY, dataUrl);
                state.selfAvatar = dataUrl;
                state.lastTreeSig = "";
                state.lastDetailSig = "";
                renderTree(true);
                renderDetails(true);
                pushLocalLog("ok", t("log.avatarSaved"));
            };
            img.src = String(reader.result || "");
        };
        reader.readAsDataURL(file);
    };
    input.click();
}

const DEFAULT_AUDIO = {
    inputDevice: null,
    outputDevice: null,
    micGain: 1.0,
    masterGain: 1.0,
    vadThreshold: 0.014,
    noiseSuppression: true,
    speechGuardStrength: 0.75,
    autoLeveling: false,
    pttEnabled: false,
    pttVkey: 0x56, // V
    sfxEnabled: true,
    sfxVolume: 0.65,
    sfxScopeChannelOnly: true,
};

const VK_LABEL_KEYS = {
    0x04: "key.middleMouse",
    0x05: "key.mouse4",
    0x06: "key.mouse5",
    0x09: "key.tab",
    0x14: "key.capsLock",
    0x20: "key.space",
    0xa0: "key.leftShift",
    0xa1: "key.rightShift",
    0xa2: "key.leftCtrl",
    0xa3: "key.rightCtrl",
    0xa4: "key.leftAlt",
    0xa5: "key.rightAlt",
    0xc0: "key.tilde",
};

function vkLabel(vk) {
    if (VK_LABEL_KEYS[vk]) return t(VK_LABEL_KEYS[vk]);
    if (vk >= 0x41 && vk <= 0x5a) return String.fromCharCode(vk);
    if (vk >= 0x30 && vk <= 0x39) return String.fromCharCode(vk);
    if (vk >= 0x70 && vk <= 0x7b) return `F${vk - 0x6f}`;
    if (vk >= 0x60 && vk <= 0x69) return `Num ${vk - 0x60}`;
    return `VK 0x${vk.toString(16).toUpperCase()}`;
}

function codeToVk(code) {
    if (/^Key([A-Z])$/.test(code)) return code.charCodeAt(3);
    if (/^Digit([0-9])$/.test(code)) return code.charCodeAt(5);
    if (/^F([1-9]|1[0-2])$/.test(code)) return 0x6f + Number(code.slice(1));
    if (/^Numpad([0-9])$/.test(code)) return 0x60 + Number(code.slice(6));
    const map = {
        Tab: 0x09,
        CapsLock: 0x14,
        Space: 0x20,
        ShiftLeft: 0xa0,
        ShiftRight: 0xa1,
        ControlLeft: 0xa2,
        ControlRight: 0xa3,
        AltLeft: 0xa4,
        AltRight: 0xa5,
        Backquote: 0xc0,
    };
    return map[code] || null;
}

function loadFavorites() {
    try {
        const raw = JSON.parse(localStorage.getItem(FAV_KEY) || "[]");
        return Array.isArray(raw) ? raw : [];
    } catch {
        return [];
    }
}

function loadAudioSettings() {
    try {
        const raw = JSON.parse(localStorage.getItem(AUDIO_KEY) || "{}");
        return { ...DEFAULT_AUDIO, ...(raw && typeof raw === "object" ? raw : {}) };
    } catch {
        return { ...DEFAULT_AUDIO };
    }
}

function loadLocalList(key) {
    try {
        const raw = JSON.parse(localStorage.getItem(key) || "[]");
        return Array.isArray(raw) ? raw : [];
    } catch {
        return [];
    }
}

function loadProfile() {
    try {
        const raw = JSON.parse(localStorage.getItem(PROFILE_KEY) || "{}");
        return {
            name: typeof raw.name === "string" ? raw.name : "",
            status: typeof raw.status === "string" ? raw.status : "online",
            bio: typeof raw.bio === "string" ? raw.bio : "",
        };
    } catch {
        return { name: "", status: "online", bio: "" };
    }
}

const state = {
    connected: false,
    connecting: false,
    serverAddr: localStorage.getItem("va_server_v3") || "127.0.0.1:9988",
    serverName: "",
    serverInfo: "",
    maxClients: 0,
    nick: localStorage.getItem("va_nick_v3") || "Friend",
    fingerprint: "",
    userId: 0,
    identityId: "",
    isAdmin: false,
    role: "user",
    roomId: 1,
    muted: false,
    deafened: false,
    micLevel: 0,
    micSpeaking: false,
    channels: [],
    users: [],
    groups: [],
    userGroups: [],
    effectivePermissions: null,
    editingGroupId: "",
    editingChannelGroupsId: null,
    peerLevels: new Map(),
    savedGains: new Map(),
    selected: { kind: "server", id: 0 },
    activeTab: "events",
    logs: [],
    lastLogSeq: 0,
    chatVersion: 0,
    lastChatMsgId: 0,
    serverMessages: [],
    channelMessages: [],
    favorites: loadFavorites(),
    pendingFavoriteAddr: "",
    pendingConnectChannel: null,
    pendingPermissionChannelId: null,
    pendingChannelEditId: null,
    chatSearch: "",
    autoReconnect: localStorage.getItem("va_auto_reconnect_v1") !== "false",
    reconnectTimer: null,
    rttMs: 0,
    packetLossPct: 0,
    reconnectRoomId: null,
    serverUpdateCurrent: "",
    serverUpdateLatest: "",
    serverUpdateAvailable: false,
    serverUpdateInstalled: false,
    serverUpdateMessage: "",
    screenShare: { enabled: true, maxWidth: 1920, maxHeight: 1080, maxFps: 30, maxBandwidthMbps: 12 },
    profile: loadProfile(),
    friends: loadLocalList(FRIENDS_KEY),
    blocked: loadLocalList(BLOCKED_KEY),
    audio: loadAudioSettings(),
    capturingPtt: false,
    micTestEnabled: false,
    pendingImage: null,
    lastError: null,
    lastTreeSig: "",
    lastDetailSig: "",
    pendingPasswordRoom: null,
    pendingModAction: null,
    deleteConfirmRoom: null,
    connectTimer: null,
    selfAvatar: loadSelfAvatar(),
};

const els = {
    form: document.getElementById("connect-form"),
    serverInput: document.getElementById("server-input"),
    nickInput: document.getElementById("nick-input"),
    serverPasswordInput: document.getElementById("server-password-input"),
    savePasswordChk: document.getElementById("save-password-chk"),
    favStarBtn: document.getElementById("fav-star-btn"),
    favoritesBtn: document.getElementById("favorites-btn"),
    connectBtn: document.getElementById("connect-btn"),
    adminBtn: document.getElementById("admin-btn"),
    adminBtnLabel: document.getElementById("admin-btn-label"),
    muteBtn: document.getElementById("mute-btn"),
    muteBtnLabel: document.getElementById("mute-btn-label"),
    deafenBtn: document.getElementById("deafen-btn"),
    deafenBtnLabel: document.getElementById("deafen-btn-label"),
    settingsBtn: document.getElementById("settings-btn"),
    favList: document.getElementById("fav-list"),
    newChannelBtn: document.getElementById("new-channel-btn"),
    treePill: document.getElementById("tree-status-pill"),
    tree: document.getElementById("channel-tree"),
    detailKind: document.getElementById("detail-kind"),
    detailBody: document.getElementById("detail-body"),
    dockPane: document.getElementById("dock-pane"),
    tabEvents: document.getElementById("tab-events"),
    tabServer: document.getElementById("tab-server"),
    tabChannel: document.getElementById("tab-channel"),
    clearLogBtn: document.getElementById("clear-log-btn"),
    logScroll: document.getElementById("log-scroll"),
    logList: document.getElementById("log-list"),
    pendingBar: document.getElementById("pending-image-bar"),
    pendingThumb: document.getElementById("pending-thumb"),
    pendingName: document.getElementById("pending-name"),
    pendingRemove: document.getElementById("pending-remove"),
    chatForm: document.getElementById("chat-form"),
    fileInput: document.getElementById("image-file-input"),
    attachBtn: document.getElementById("attach-btn"),
    chatInput: document.getElementById("chat-input"),
    chatSearchInput: document.getElementById("chat-search-input"),
    statusDot: document.getElementById("status-dot"),
    statusText: document.getElementById("status-text"),
    errorChip: document.getElementById("error-chip"),
    txModeChip: document.getElementById("tx-mode-chip"),
    tlsChip: document.getElementById("tls-chip"),
    treePane: document.getElementById("tree-pane"),
    vSplitter: document.getElementById("v-splitter"),
    hSplitter: document.getElementById("h-splitter"),
    ctxMenu: document.getElementById("ctx-menu"),
    settingsModal: document.getElementById("settings-modal"),
    refreshDevicesBtn: document.getElementById("refresh-devices-btn"),
    setInputDevice: document.getElementById("set-input-device"),
    setOutputDevice: document.getElementById("set-output-device"),
    setMicGain: document.getElementById("set-mic-gain"),
    setMicGainVal: document.getElementById("set-mic-gain-val"),
    setMasterGain: document.getElementById("set-master-gain"),
    setMasterGainVal: document.getElementById("set-master-gain-val"),
    setNsEnabled: document.getElementById("set-ns-enabled"),
    setAutoLeveling: document.getElementById("set-auto-leveling"),
    micTestBtn: document.getElementById("mic-test-btn"),
    micTestStatus: document.getElementById("mic-test-status"),
    modeVadBtn: document.getElementById("mode-vad-btn"),
    modePttBtn: document.getElementById("mode-ptt-btn"),
    vadPanel: document.getElementById("vad-panel"),
    pttPanel: document.getElementById("ptt-panel"),
    vadMeterFill: document.getElementById("vad-meter-fill"),
    vadMarker: document.getElementById("vad-threshold-marker"),
    setVadThreshold: document.getElementById("set-vad-threshold"),
    setVadVal: document.getElementById("set-vad-val"),
    vadHint: document.getElementById("vad-hint"),
    setPttSelect: document.getElementById("set-ptt-select"),
    recordPttBtn: document.getElementById("record-ptt-btn"),
    setSfxEnabled: document.getElementById("set-sfx-enabled"),
    setSfxChannelOnly: document.getElementById("set-sfx-channel-only"),
    setAutoReconnect: document.getElementById("set-auto-reconnect"),
    setSfxVol: document.getElementById("set-sfx-vol"),
    setSfxVolVal: document.getElementById("set-sfx-vol-val"),
    resetAudioBtn: document.getElementById("reset-audio-btn"),
    adminModal: document.getElementById("admin-modal"),
    adminForm: document.getElementById("admin-form"),
    adminTokenInput: document.getElementById("admin-token-input"),
    adminPanelModal: document.getElementById("admin-panel-modal"),
    adminUserRoleList: document.getElementById("admin-user-role-list"),
    adminChannelRoleList: document.getElementById("admin-channel-role-list"),
    adminAuditList: document.getElementById("admin-audit-list"),
    adminGroupList: document.getElementById("admin-group-list"),
    newGroupBtn: document.getElementById("new-group-btn"),
    claimOwnerBtn: document.getElementById("claim-owner-btn"),
    groupModal: document.getElementById("group-modal"),
    groupModalTitle: document.getElementById("group-modal-title"),
    channelGroupsTitle: document.getElementById("channel-groups-title"),
    channelBasicFields: document.getElementById("channel-basic-fields"),
    groupForm: document.getElementById("group-form"),
    groupNameInput: document.getElementById("group-name-input"),
    groupPermissions: document.getElementById("group-permissions"),
    channelGroupsModal: document.getElementById("channel-groups-modal"),
    channelGroupsForm: document.getElementById("channel-groups-form"),
    channelGroupsList: document.getElementById("channel-groups-list"),
    unbanSection: document.getElementById("unban-section"),
    unbanForm: document.getElementById("unban-form"),
    unbanIdentity: document.getElementById("unban-identity"),
    adminPanelNewChannel: document.getElementById("admin-panel-new-channel"),
    serverSettingsForm: document.getElementById("server-settings-form"),
    serverNameInput: document.getElementById("server-name-input"),
    serverSlotsInput: document.getElementById("server-slots-input"),
    screenShareEnabled: document.getElementById("screen-share-enabled"),
    screenShareWidth: document.getElementById("screen-share-width"),
    screenShareHeight: document.getElementById("screen-share-height"),
    screenShareFps: document.getElementById("screen-share-fps"),
    screenShareBandwidth: document.getElementById("screen-share-bandwidth"),
    rotateAdminTokenBtn: document.getElementById("rotate-admin-token-btn"),
    checkServerUpdateBtn: document.getElementById("check-server-update-btn"),
    serverUpdateStatus: document.getElementById("server-update-status"),
    kickModal: document.getElementById("kick-modal"),
    kickForm: document.getElementById("kick-form"),
    kickTitle: document.getElementById("kick-modal-title"),
    kickReasonInput: document.getElementById("kick-reason-input"),
    kickSubmitBtn: document.querySelector("#kick-form button[type='submit']"),
    favoriteModal: document.getElementById("favorite-modal"),
    favoriteForm: document.getElementById("favorite-form"),
    favoriteAddress: document.getElementById("favorite-address-input"),
    favoriteNick: document.getElementById("favorite-nick-input"),
    favoritePassword: document.getElementById("favorite-password-input"),
    favoriteAuto: document.getElementById("favorite-auto-input"),
    favoriteChannel: document.getElementById("favorite-channel-select"),
    favoriteChannelPassword: document.getElementById("favorite-channel-password-input"),
    favoriteRemove: document.getElementById("favorite-remove-btn"),
    channelModal: document.getElementById("channel-modal"),
    channelForm: document.getElementById("channel-form"),
    channelTitle: document.getElementById("channel-modal-title"),
    channelSubmit: document.getElementById("channel-submit"),
    channelPermissions: document.getElementById("channel-permissions"),
    chName: document.getElementById("ch-name-input"),
    chDesc: document.getElementById("ch-desc-input"),
    chPass: document.getElementById("ch-pass-input"),
    chLimit: document.getElementById("ch-limit-input"),
    chRole: document.getElementById("ch-role-input"),
    chParent: document.getElementById("ch-parent-input"),
    permCanJoin: document.getElementById("perm-can-join"),
    permCanSpeak: document.getElementById("perm-can-speak"),
    permLobby: document.getElementById("perm-lobby"),
    permLobbyPermissions: document.getElementById("perm-lobby-permissions"),
    permCanChat: document.getElementById("perm-can-chat"),
    permCanMute: document.getElementById("perm-can-mute"),
    permCanMove: document.getElementById("perm-can-move"),
    permCanManage: document.getElementById("perm-can-manage"),
    pwModal: document.getElementById("password-modal"),
    pwForm: document.getElementById("password-form"),
    pwTitle: document.getElementById("pw-modal-title"),
    pwInput: document.getElementById("pw-input"),
    profileModal: document.getElementById("profile-modal"),
    profileForm: document.getElementById("profile-form"),
    profileName: document.getElementById("profile-name-input"),
    profileStatus: document.getElementById("profile-status-input"),
    profileBio: document.getElementById("profile-bio-input"),
    socialModal: document.getElementById("social-modal"),
    friendsList: document.getElementById("friends-list"),
    blockedList: document.getElementById("blocked-list"),
    lightbox: document.getElementById("lightbox"),
    lightboxImg: document.getElementById("lightbox-img"),
};

els.serverInput.value = state.serverAddr;
els.nickInput.value = state.nick;

document.addEventListener("keydown", (e) => {
    if (state.capturingPtt) return;
    const k = e.key.toLowerCase();
    if (
        e.key === "F5" ||
        ((e.ctrlKey || e.metaKey) && (k === "r" || k === "+" || k === "-" || k === "=" || k === "0"))
    ) {
        e.preventDefault();
    }
});

function fmtTime(ms) {
    const d = ms ? new Date(ms) : new Date();
    const p = (n) => String(n).padStart(2, "0");
    return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

function getChannel(id) {
    return state.channels.find((c) => c.id === id) || null;
}

function getUser(id) {
    return state.users.find((u) => u.userId === id) || null;
}

function isAllowedImageDataUrl(url) {
    return (
        typeof url === "string" &&
        /^data:image\/(png|jpeg|webp|gif);base64,[A-Za-z0-9+/=]+$/.test(url)
    );
}

function triggerSfx(kind) {
    if (!state.audio.sfxEnabled || !state.connected || !invoke) return;
    invoke("play_sfx", { kind }).catch(() => { });
}

/* ===== Ustawienia audio, NS, VAD, SFX i PTT ===== */
function saveAndSyncAudio() {
    localStorage.setItem(AUDIO_KEY, JSON.stringify(state.audio));
    syncSettingsUi();
    renderTopbar();
    if (invoke && state.connected) {
        invoke("update_audio_settings", { settings: { ...state.audio, speechGuardStrength: state.audio?.speechGuardStrength ?? 0.75 } }).catch((e) =>
            pushLocalLog("err", String(e))
        );
    }
}

function ensurePttOption(vk) {
    for (const o of Array.from(els.setPttSelect.options)) {
        const num = Number(o.value);
        if (num) o.textContent = vkLabel(num);
    }
    const val = String(vk);
    let opt = Array.from(els.setPttSelect.options).find((o) => o.value === val);
    if (!opt) {
        opt = document.createElement("option");
        opt.value = val;
        opt.textContent = vkLabel(vk);
        els.setPttSelect.appendChild(opt);
    }
    els.setPttSelect.value = val;
}

// Loudness is perceived logarithmically, so meters and the VAD slider use decibels.
const LEVEL_MIN_DB = -60;
const LEVEL_MAX_DB = -12;

function levelToPct(rms) {
    if (!(rms > 0)) return 0;
    const pct = (20 * Math.log10(rms) - LEVEL_MIN_DB) / (LEVEL_MAX_DB - LEVEL_MIN_DB) * 100;
    return Math.min(100, Math.max(0, Math.round(pct)));
}

function pctToLevel(pct) {
    return pct > 0 ? 10 ** ((LEVEL_MIN_DB + (pct / 100) * (LEVEL_MAX_DB - LEVEL_MIN_DB)) / 20) : 0;
}

let vadShownPct = 0;

function renderVadMeter() {
    const live = state.connected && !state.muted && !state.deafened;
    // Rise at once, fall gradually so short peaks stay readable.
    vadShownPct = live ? Math.max(levelToPct(state.micLevel), vadShownPct - 2) : 0;
    els.vadMeterFill.style.width = `${vadShownPct}%`;
    els.vadMeterFill.classList.toggle("open", state.connected && state.micSpeaking);
}

async function pollMicLevel() {
    if (!state.connected || els.settingsModal.classList.contains("hidden")) return;
    const levels = await invoke("get_levels");
    state.micLevel = levels.micLevel;
    state.micSpeaking = levels.micSpeaking;
    renderVadMeter();
}

function syncSettingsUi() {
    const a = state.audio;
    const micPct = Math.round(a.micGain * 100);
    const masterPct = Math.round(a.masterGain * 100);
    const vadPct = levelToPct(a.vadThreshold);
    const sfxPct = Math.round(a.sfxVolume * 100);

    els.setMicGain.value = String(micPct);
    els.setMicGainVal.textContent = `${micPct}%`;
    els.setMasterGain.value = String(masterPct);
    els.setMasterGainVal.textContent = `${masterPct}%`;
    els.setAutoLeveling.checked = Boolean(a.autoLeveling);
    els.setNsEnabled.checked = Boolean(a.noiseSuppression);
    const sgPct = Math.round(((a.speechGuardStrength ?? 0.75) * 100));
    const sgEl = document.getElementById("speechGuardRange");
    const sgVal = document.getElementById("speechGuardVal");
    if (sgEl) sgEl.value = String(sgPct);
    if (sgVal) sgVal.textContent = `${sgPct}%`;

    els.setVadThreshold.value = String(vadPct);
    els.setVadVal.textContent = vadPct === 0 ? t("audio.vadOff") : `${vadPct}%`;
    els.vadMarker.style.left = `${vadPct}%`;

    els.modeVadBtn.classList.toggle("active", !a.pttEnabled);
    els.modePttBtn.classList.toggle("active", a.pttEnabled);
    els.vadPanel.classList.toggle("hidden", a.pttEnabled);
    els.pttPanel.classList.toggle("hidden", !a.pttEnabled);

    els.setSfxEnabled.checked = Boolean(a.sfxEnabled);
    els.setSfxChannelOnly.checked = Boolean(a.sfxScopeChannelOnly);
    els.setAutoReconnect.checked = state.autoReconnect;
    els.setSfxVol.value = String(sfxPct);
    els.setSfxVolVal.textContent = `${sfxPct}%`;

    ensurePttOption(a.pttVkey);
    els.vadHint.textContent = state.connected
        ? t("audio.vadHintLive")
        : t("audio.vadHintOffline");
}

async function refreshAudioDevices() {
    if (!invoke) return;
    try {
        const info = await invoke("get_audio_devices");
        const populate = (selectEl, items, defaultName, currentVal) => {
            selectEl.innerHTML = "";
            const defOpt = document.createElement("option");
            defOpt.value = "";
            defOpt.textContent = defaultName
                ? t("audio.sysDefaultNamed", { name: defaultName })
                : t("audio.sysDefault");
            selectEl.appendChild(defOpt);
            for (const name of items || []) {
                const opt = document.createElement("option");
                opt.value = name;
                opt.textContent = name;
                selectEl.appendChild(opt);
            }
            selectEl.value = currentVal || "";
        };
        populate(els.setInputDevice, info.inputs, info.defaultInput, state.audio.inputDevice);
        populate(els.setOutputDevice, info.outputs, info.defaultOutput, state.audio.outputDevice);
    } catch (err) {
        pushLocalLog("err", t("log.audioDevicesErr", { err }));
    }
}

function stopPttCapture() {
    if (!state.capturingPtt) return;
    state.capturingPtt = false;
    els.recordPttBtn.textContent = t("audio.recordKey");
    els.recordPttBtn.classList.remove("btn-accent");
    els.recordPttBtn.classList.add("btn-subtle");
    window.removeEventListener("keydown", onCaptureKey, true);
    window.removeEventListener("mousedown", onCaptureMouse, true);
}

function onCaptureKey(e) {
    e.preventDefault();
    e.stopPropagation();
    if (e.code === "Escape") {
        stopPttCapture();
        return;
    }
    const vk = codeToVk(e.code);
    if (vk) {
        state.audio.pttVkey = vk;
        stopPttCapture();
        saveAndSyncAudio();
    }
}

function onCaptureMouse(e) {
    const map = { 1: 0x04, 3: 0x05, 4: 0x06 };
    const vk = map[e.button];
    if (!vk) return;
    e.preventDefault();
    e.stopPropagation();
    state.audio.pttVkey = vk;
    stopPttCapture();
    saveAndSyncAudio();
}

function startPttCapture() {
    if (state.capturingPtt) {
        stopPttCapture();
        return;
    }
    state.capturingPtt = true;
    els.recordPttBtn.textContent = t("audio.pressKey");
    els.recordPttBtn.classList.remove("btn-subtle");
    els.recordPttBtn.classList.add("btn-accent");
    window.addEventListener("keydown", onCaptureKey, true);
    window.addEventListener("mousedown", onCaptureMouse, true);
}


function setMicTest(enabled) {
    const next = Boolean(enabled && !state.deafened);
    state.micTestEnabled = next;
    if (els.micTestBtn) {
        els.micTestBtn.textContent = next ? t("audio.micTestStop") : t("audio.micTestStart");
        els.micTestBtn.classList.toggle("btn-accent", next);
        els.micTestBtn.classList.toggle("btn-subtle", !next);
    }
    if (els.micTestStatus) {
        els.micTestStatus.textContent = next ? t("audio.micTestActive") : t("audio.micTestHint");
    }
    invoke?.("set_mic_test", { enabled: next }).catch(() => {});
}
function openSettingsModal() {
    hideContextMenu();
    syncSettingsUi();
    refreshAudioDevices();
    els.settingsModal.classList.remove("hidden");
}

/* ===== Ulubione ===== */
function saveFavorites() {
    localStorage.setItem(FAV_KEY, JSON.stringify(state.favorites));
    renderFavorites();
    renderTopbar();
}

function findFavorite(addr) {
    return state.favorites.find((f) => f.addr.toLowerCase() === addr.trim().toLowerCase());
}

function saveSocialLists() {
    localStorage.setItem(FRIENDS_KEY, JSON.stringify(state.friends));
    localStorage.setItem(BLOCKED_KEY, JSON.stringify(state.blocked));
    renderSocialLists();
}

function findFriend(identityId) {
    return state.friends.find((item) => item.identityId === identityId);
}

function isBlocked(identityId) {
    return state.blocked.some((item) => item.identityId === identityId);
}

function addFriend(user) {
    if (!user?.identityId || findFriend(user.identityId)) return;
    state.friends.push({
        identityId: user.identityId,
        nick: user.nick,
    });
    saveSocialLists();
    pushLocalLog("ok", t("social.friendAdded", { nick: user.nick }));
}

function unblockIdentity(identityId) {
    state.blocked = state.blocked.filter((item) => item.identityId !== identityId);
    saveSocialLists();
}

function toggleBlocked(user) {
    if (!user?.identityId) return;
    if (isBlocked(user.identityId)) {
        unblockIdentity(user.identityId);
        pushLocalLog("ok", t("social.userUnblocked", { nick: user.nick }));
    } else {
        state.blocked.push({
            identityId: user.identityId,
            nick: user.nick,
        });
        setPeerGain(user.userId, 0);
        saveSocialLists();
        pushLocalLog("ok", t("social.userBlocked", { nick: user.nick }));
    }
}

function openProfileModal() {
    els.profileName.value = state.profile.name || state.nick;
    els.profileStatus.value = state.profile.status || "online";
    els.profileBio.value = state.profile.bio || "";
    els.profileModal.classList.remove("hidden");
    els.profileName.focus();
}

function openSocialModal() {
    renderSocialLists();
    els.socialModal.classList.remove("hidden");
}

function renderSocialLists() {
    els.friendsList.innerHTML = "";
    els.blockedList.innerHTML = "";

    const renderRows = (container, items, blocked) => {
        if (items.length === 0) {
            const empty = document.createElement("span");
            empty.className = "muted-label";
            empty.textContent = t("social.empty");
            container.appendChild(empty);
            return;
        }
        for (const item of items) {
            const row = document.createElement("div");
            row.className = "social-row";
            const name = document.createElement("span");
            name.textContent = item.nick;
            const remove = document.createElement("button");
            remove.type = "button";
            remove.className = "btn btn-subtle";
            remove.textContent = blocked ? t("social.unblock") : t("social.remove");
            remove.addEventListener("click", () => {
                if (blocked) unblockIdentity(item.identityId);
                else {
                    state.friends = state.friends.filter((entry) => entry.identityId !== item.identityId);
                    saveSocialLists();
                }
            });
            row.append(name, remove);
            container.appendChild(row);
        }
    };
    renderRows(els.friendsList, state.friends, false);
    renderRows(els.blockedList, state.blocked, true);
}

els.profileForm.addEventListener("submit", (e) => {
    e.preventDefault();
    state.profile = {
        name: els.profileName.value.trim(),
        status: els.profileStatus.value,
        bio: els.profileBio.value.trim(),
    };
    localStorage.setItem(PROFILE_KEY, JSON.stringify(state.profile));
    if (state.profile.name) {
        els.nickInput.value = state.profile.name;
        localStorage.setItem("va_nick_v3", state.profile.name);
        state.nick = state.profile.name;
    }
    els.profileModal.classList.add("hidden");
    pushLocalLog("ok", t("profile.saved"));
    renderTopbar();
    renderDetails(true);
});

function toggleCurrentFavorite() {
    const addr = els.serverInput.value.trim();
    const nick = els.nickInput.value.trim() || t("user.defaultNick");
    if (!addr) return;
    const idx = state.favorites.findIndex((f) => f.addr.toLowerCase() === addr.toLowerCase());
    if (idx >= 0) {
        state.favorites.splice(idx, 1);
        pushLocalLog("info", t("log.favRemoved", { addr }));
    } else {
        state.favorites.push({
            addr,
            nick,
            fingerprint: state.connected && state.serverAddr === addr ? state.fingerprint : "", password: els.savePasswordChk?.checked ? (els.serverPasswordInput?.value || "").trim() : "",
        });
        pushLocalLog("ok", t("log.favAdded", { addr }));
    }
    saveFavorites();
    if (idx < 0) {
        openFavoriteModal(findFavorite(addr));
    }
}

function pinCurrentServer() {
    if (!state.connected || !state.fingerprint) return;
    const existing = findFavorite(state.serverAddr);
    if (existing) {
        existing.fingerprint = state.fingerprint;
        existing.nick = state.nick;
    } else {
        state.favorites.push({
            addr: state.serverAddr,
            nick: state.nick,
            fingerprint: state.fingerprint,
        });
    }
    pushLocalLog("ok", t("log.tlsPinned", { server: state.serverAddr }));
    saveFavorites();
    state.lastDetailSig = "";
    renderDetails(true);
}

function renderFavorites() {
    els.favList.innerHTML = "";
    if (state.favorites.length === 0) {
        const empty = document.createElement("span");
        empty.className = "fav-empty";
        empty.textContent = t("fav.empty");
        els.favList.appendChild(empty);
        return;
    }
    for (const fav of state.favorites) {
        const chip = document.createElement("div");
        chip.className = "fav-chip";
        chip.classList.toggle("auto-connect", Boolean(fav.autoConnect));
        chip.setAttribute("role", "button");
        chip.setAttribute("tabindex", "0");
        chip.title = fav.fingerprint ? `${fav.addr} (${t("fav.tlsPinned")})` : fav.addr;

        if (fav.fingerprint) {
            const lock = document.createElement("span");
            lock.className = "fav-pin";
            lock.textContent = "🔒";
            chip.appendChild(lock);
        }

        const label = document.createElement("span");
        label.textContent = fav.nick ? `${fav.addr} (${fav.nick})` : fav.addr;
        chip.appendChild(label);
        const menu = document.createElement("span");
        menu.className = "fav-menu";
        menu.textContent = "⋯";
        chip.appendChild(menu);

        const connect = () => connectFavorite(fav);
        chip.addEventListener("click", connect);
        chip.addEventListener("contextmenu", (event) => {
            event.preventDefault();
            event.stopPropagation();
            openFavoriteModal(fav);
        });
        chip.addEventListener("keydown", (e) => {
            if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                connect();
            } else if ((e.shiftKey && e.key === "F10") || e.key === "ContextMenu") {
                e.preventDefault();
                openFavoriteModal(fav);
            }
        });

        els.favList.appendChild(chip);
    }
}

async function connectFavorite(fav) {
    if (!fav?.addr) return;
    if (state.connected && state.serverAddr === fav.addr) {
        return;
    }
    els.serverInput.value = fav.addr;
    els.nickInput.value = fav.nick || els.nickInput.value;
    els.serverPasswordInput.value = fav.password || "";
    if (els.savePasswordChk) els.savePasswordChk.checked = Boolean(fav.password);
    if (state.connected || state.connecting) {
        await doDisconnect();
        state.connected = false;
        state.connecting = false;
    }
    renderTopbar();
    await doConnect(fav.fingerprint || null, {
        channelId: Number.isFinite(Number(fav.channelId)) ? Number(fav.channelId) : null,
        channelName: fav.channelName || "",
        channelPassword: fav.channelPassword || "",
    });
}

function openFavoriteModal(fav) {
    state.pendingFavoriteAddr = fav.addr;
    els.favoriteAddress.value = fav.addr;
    els.favoriteNick.value = fav.nick || "";
    els.favoritePassword.value = fav.password || "";
    els.favoriteAuto.checked = Boolean(fav.autoConnect);
    els.favoriteChannelPassword.value = fav.channelPassword || "";
    els.favoriteChannel.innerHTML = "";
    const defaultOption = document.createElement("option");
    defaultOption.value = "";
    defaultOption.textContent = t("fav.channelDefault");
    els.favoriteChannel.appendChild(defaultOption);

    if (state.connected && state.serverAddr === fav.addr) {
        for (const channel of state.channels) {
            if (!channel.permissions?.canJoin) continue;
            const option = document.createElement("option");
            option.value = String(channel.id);
            option.textContent = channel.parentId ? `↳ ${channel.name}` : channel.name;
            els.favoriteChannel.appendChild(option);
        }
    } else if (fav.channelName) {
        const option = document.createElement("option");
        option.value = fav.channelId ? String(fav.channelId) : `name:${fav.channelName}`;
        option.textContent = fav.channelName;
        els.favoriteChannel.appendChild(option);
    }

    if (fav.channelId != null) {
        els.favoriteChannel.value = String(fav.channelId);
    } else if (fav.channelName) {
        els.favoriteChannel.value = `name:${fav.channelName}`;
    } else {
        els.favoriteChannel.value = "";
    }
    els.favoriteModal.classList.remove("hidden");
    els.favoriteNick.focus();
}

els.favoriteRemove.addEventListener("click", () => {
    state.favorites = state.favorites.filter((fav) => fav.addr !== state.pendingFavoriteAddr);
    state.pendingFavoriteAddr = "";
    els.favoriteModal.classList.add("hidden");
    saveFavorites();
});

els.favoriteForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const fav = findFavorite(state.pendingFavoriteAddr);
    if (!fav) return;

    fav.nick = els.favoriteNick.value.trim();
    fav.password = els.favoritePassword.value.trim();
    fav.channelPassword = els.favoriteChannelPassword.value.trim();
    const channelValue = els.favoriteChannel.value;
    if (channelValue && channelValue.startsWith("name:")) {
        fav.channelId = null;
        fav.channelName = channelValue.slice("name:".length);
    } else if (channelValue) {
        fav.channelId = Number(channelValue);
        const channel = state.channels.find((item) => item.id === fav.channelId);
        fav.channelName = channel?.name || "";
    } else {
        fav.channelId = null;
        fav.channelName = "";
        fav.channelPassword = "";
    }
    for (const item of state.favorites) {
        item.autoConnect = item.addr === fav.addr ? els.favoriteAuto.checked : false;
    }
    saveFavorites();

    els.favoriteModal.classList.add("hidden");
});

function localizeMessage(text) {
    return window.SquadI18n?.localizeMessage(text) ?? text;
}

function pushLocalLog(kind, text) {
    state.logs.push({ time: fmtTime(), kind, text: localizeMessage(text) });
    if (state.logs.length > 200) state.logs.shift();
    if (state.activeTab === "events") renderBottom();
}

function setPeerGain(userId, gain) {
    const clamped = Math.max(0, Math.min(2, gain));
    state.savedGains.set(userId, clamped);
    if (state.connected) {
        invoke?.("set_peer_gain", { senderId: userId, gain: clamped }).catch(() => { });
    }
    state.lastDetailSig = "";
    renderDetails(true);
}

function openAdminModal() {
    if (!state.connected) return;
    if (canOpenAdminPanel()) {
        openAdminPanel();
        return;
    }
    els.adminTokenInput.value = "";
    els.adminModal.classList.remove("hidden");
    els.adminTokenInput.focus();
}

function hasPermission(permission) {
    if (state.role === "owner") return true;
    if (state.effectivePermissions) return state.effectivePermissions.includes(permission);
    if (["join", "speak", "chat", "sendImages", "poke"].includes(permission)) return true;
    if (state.role === "administrator") return true;
    return state.role === "moderator" && [
        "kick", "warn", "timeout", "mute", "deafen", "move",
    ].includes(permission);
}

function canOpenAdminPanel() {
    return state.role === "owner" || [
        "manageGroups", "createChannel", "editChannel", "deleteChannel", "manageChannelPermissions", "unban",
    ].some(hasPermission);
}

const GROUP_PERMISSION_CATEGORIES = {
    voice: ["join", "speak", "poke"],
    chat: ["chat", "sendImages"],
    channels: ["createChannel", "editChannel", "deleteChannel", "manageChannelPermissions"],
    moderation: ["mute", "deafen", "move", "warn", "timeout", "kick", "ban", "unban"],
    management: ["manageGroups"],
};

function groupCheckbox(group, checked) {
    const label = document.createElement("label");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.value = group.id;
    input.checked = checked;
    const name = document.createElement("span");
    name.textContent = group.name;
    label.append(input, name);
    return label;
}

function openGroupEditor(group = null) {
    state.editingGroupId = group?.id || "";
    els.groupNameInput.value = group?.name || "";
    els.groupPermissions.innerHTML = "";
    for (const [category, permissions] of Object.entries(GROUP_PERMISSION_CATEGORIES)) {
        const fieldset = document.createElement("fieldset");
        fieldset.className = "permission-category";
        const legend = document.createElement("legend");
        legend.textContent = t(`groups.category.${category}`);
        fieldset.appendChild(legend);
        for (const permission of permissions) {
            const label = document.createElement("label");
            const input = document.createElement("input");
            input.type = "checkbox";
            input.value = permission;
            input.checked = group?.permissions.includes(permission) || false;
            const text = document.createElement("span");
            text.textContent = t(`groups.permission.${permission}`);
            label.append(input, text);
            fieldset.appendChild(label);
        }
        els.groupPermissions.appendChild(fieldset);
    }
    if (els.groupModalTitle) els.groupModalTitle.textContent = t(group ? "groups.edit" : "groups.create");
    els.groupModal.classList.remove("hidden");
    els.groupNameInput.focus();
}

function openChannelGroups(channel) {
    state.editingChannelGroupsId = channel.id;
    if (els.channelGroupsTitle) els.channelGroupsTitle.textContent = `${t("groups.channelAccess")}: ${channel.name}`;
    els.channelGroupsList.innerHTML = "";
    for (const group of state.groups) {
        els.channelGroupsList.appendChild(groupCheckbox(group, (channel.allowedGroups || []).includes(group.id)));
    }
    els.channelGroupsModal.classList.remove("hidden");
}

function openAdminPanel() {
    if (els.rotateAdminTokenBtn) els.rotateAdminTokenBtn.disabled = state.role !== "owner";
    if (els.checkServerUpdateBtn) els.checkServerUpdateBtn.disabled = state.role !== "owner";
    if (els.claimOwnerBtn) els.claimOwnerBtn.classList.toggle("hidden", state.role === "owner");
    if (els.unbanSection) els.unbanSection.classList.toggle("hidden", !hasPermission("unban"));
    if (els.newGroupBtn) els.newGroupBtn.disabled = !hasPermission("manageGroups") || !state.groups.length;
    if (els.adminPanelNewChannel) els.adminPanelNewChannel.disabled = !hasPermission("createChannel");
    if (els.serverSettingsForm) {
        const canEdit = state.role === "owner" || state.role === "administrator";
        els.serverNameInput.value = state.serverName || "";
        els.serverSlotsInput.value = String(state.maxClients || 500);
        els.screenShareEnabled.checked = state.screenShare?.enabled !== false;
        els.screenShareWidth.value = String(state.screenShare?.maxWidth || 1920);
        els.screenShareHeight.value = String(state.screenShare?.maxHeight || 1080);
        els.screenShareFps.value = String(state.screenShare?.maxFps || 30);
        els.screenShareBandwidth.value = String(state.screenShare?.maxBandwidthMbps || 12);
        els.serverNameInput.disabled = !canEdit;
        els.serverSlotsInput.disabled = !canEdit;
        for (const el of [els.screenShareEnabled, els.screenShareWidth, els.screenShareHeight, els.screenShareFps, els.screenShareBandwidth]) {
            if (el) el.disabled = !canEdit;
        }
        els.serverSettingsForm.querySelector("button[type='submit']").disabled = !canEdit;
    }
    if (els.adminGroupList) {
        els.adminGroupList.innerHTML = "";
        for (const group of state.groups) {
            const row = document.createElement("div");
            row.className = "admin-role-row";
            const name = adminRowTitle(group.name, t("groups.permissionCount", { count: group.permissions.length }));
            const edit = document.createElement("button");
            edit.type = "button";
            edit.className = "btn btn-subtle";
            edit.textContent = t("admin.edit");
            edit.disabled = !hasPermission("manageGroups");
            edit.addEventListener("click", () => openGroupEditor(group));
            const remove = document.createElement("button");
            remove.type = "button";
            remove.className = "btn btn-danger-outline";
            remove.textContent = t("groups.delete");
            remove.disabled = group.id === "guest" || !hasPermission("manageGroups");
            if (group.id === "guest") remove.title = t("groups.guestLocked");
            remove.addEventListener("click", async () => {
                if (!window.confirm(t("groups.confirmDelete", { name: group.name }))) return;
                try { await invoke?.("delete_group", { groupId: group.id }); }
                catch (error) { pushLocalLog("err", String(error)); }
            });
            row.append(name, edit, remove);
            els.adminGroupList.appendChild(row);
        }
    }
    els.adminUserRoleList.innerHTML = "";
    for (const user of state.users) {
        if (user.userId === state.userId) continue;
        const row = document.createElement("div");
        row.className = "admin-role-row admin-user-card";
        const name = document.createElement("span");
        name.textContent = user.nick;
        const select = document.createElement("select");
        for (const role of ["user", "moderator", "administrator"]) {
            const option = document.createElement("option");
            option.value = role;
            option.textContent = roleLabel(role);
            option.selected = (user.role || (user.isAdmin ? "administrator" : "user")) === role;
            select.appendChild(option);
        }
        if (state.role === "owner") {
            const ownerOption = document.createElement("option");
            ownerOption.value = "owner";
            ownerOption.textContent = t("admin.roleOwner");
            ownerOption.selected = user.role === "owner";
            select.appendChild(ownerOption);
        }
        select.disabled = state.role !== "owner";
        if (select.disabled) select.title = t("admin.ownerOnly");
        select.addEventListener("change", () => {
            const role = select.value;
            if (!window.confirm(t("admin.confirmRoleChange", { nick: user.nick, role: roleLabel(role) }))) {
                openAdminPanel();
                return;
            }
            invoke?.("set_user_role", { targetUserId: user.userId, role })
                .catch((e) => pushLocalLog("err", String(e)));
        });
        row.append(name, select);
        els.adminUserRoleList.appendChild(row);
        if (hasPermission("manageGroups") && state.groups.length) {
            const memberships = document.createElement("div");
            memberships.className = "member-groups";
            const caption = document.createElement("span");
            caption.className = "settings-hint";
            caption.textContent = `${t("groups.title")}:`;
            memberships.appendChild(caption);
            for (const group of state.groups.filter((item) => item.id !== "guest")) {
                const label = groupCheckbox(group, (user.groups || []).includes(group.id));
                const input = label.querySelector("input");
                input.addEventListener("change", async () => {
                    const ids = [...memberships.querySelectorAll("input:checked")].map((item) => item.value);
                    try { await invoke?.("set_user_groups", { targetUserId: user.userId, groupIds: ids }); }
                    catch (error) { pushLocalLog("err", String(error)); }
                });
                memberships.appendChild(label);
            }
            row.appendChild(memberships);
        } else if (user.groups?.length) {
            const summary = document.createElement("span");
            summary.className = "member-groups settings-hint";
            summary.textContent = `${t("groups.title")}: ${groupNames(user.groups)}`;
            row.appendChild(summary);
        }
    }
    if (!els.adminUserRoleList.children.length) {
        const empty = document.createElement("p");
        empty.className = "settings-hint";
        empty.textContent = t("admin.noOtherUsers");
        els.adminUserRoleList.appendChild(empty);
    }

    els.adminChannelRoleList.innerHTML = "";
    for (const channel of channelsInTreeOrder(state.channels)) {
        const row = document.createElement("div");
        row.className = "admin-role-row" + (channel.parentId ? " admin-subchannel" : "");
        const accessInfo = [
            channel.minRole && channel.minRole !== "user"
                ? t("admin.fromRole", { role: roleLabel(channel.minRole) }) : t("channel.roleAll"),
        ];
        if (channel.allowedGroups?.length) accessInfo.push(`${t("groups.title")}: ${groupNames(channel.allowedGroups)}`);
        if (channel.hasPassword) accessInfo.push("🔒");
        const name = adminRowTitle(channel.parentId ? `↳ ${channel.name}` : channel.name, accessInfo.join(" · "));
        const edit = document.createElement("button");
        edit.type = "button";
        edit.className = "btn btn-subtle";
        edit.textContent = t("admin.edit");
        edit.disabled = !hasPermission("editChannel");
        edit.addEventListener("click", () => openChannelEditModal(channel));
        const permissions = document.createElement("button");
        permissions.type = "button";
        permissions.className = "btn btn-subtle";
        permissions.textContent = t("admin.permissions");
        permissions.disabled = !hasPermission("manageChannelPermissions");
        permissions.addEventListener("click", () => openChannelPermissionsModal(channel));
        const access = document.createElement("button");
        access.type = "button";
        access.className = "btn btn-subtle";
        access.textContent = t("groups.channelAccess");
        access.disabled = !hasPermission("manageChannelPermissions") || !state.groups.length;
        access.addEventListener("click", () => openChannelGroups(channel));
        row.append(name, edit, permissions, access);
        els.adminChannelRoleList.appendChild(row);
    }
    els.adminAuditList.innerHTML = "";
    const auditHint = document.createElement("span");
    auditHint.className = "muted-label";
    auditHint.textContent = t("admin.auditHint");
    els.adminAuditList.appendChild(auditHint);
    els.adminPanelModal.classList.remove("hidden");
}

function roleLabel(role) {
    return t({
        owner: "admin.roleOwner",
        administrator: "admin.roleAdministrator",
        moderator: "admin.roleModerator",
    }[role] || "admin.roleUser");
}

function groupNames(ids) {
    return (ids || []).map((id) => state.groups.find((group) => group.id === id)?.name || id).join(", ");
}

function adminRowTitle(title, subtitle) {
    const wrap = document.createElement("span");
    wrap.className = "admin-row-title";
    const name = document.createElement("strong");
    name.textContent = title;
    const hint = document.createElement("span");
    hint.className = "settings-hint";
    hint.textContent = subtitle;
    wrap.append(name, hint);
    return wrap;
}

function channelsInTreeOrder(channels) {
    const roots = channels.filter((ch) => !ch.parentId || !channels.some((other) => other.id === ch.parentId));
    return roots.flatMap((root) => [root, ...channels.filter((ch) => ch.parentId === root.id && ch !== root)]);
}

function createRoleBadge(user) {
    const role = user.role || (user.isAdmin ? "administrator" : "user");
    if (role === "user") return null;
    const badge = document.createElement("span");
    badge.className = `admin-badge role-${role}`;
    badge.textContent = role === "owner" ? t("admin.roleOwner") : role === "moderator" ? "Mod" : "Admin";
    badge.title = roleLabel(role);
    return badge;
}

function openChannelEditModal(channel) {
    state.pendingPermissionChannelId = null;
    state.pendingChannelEditId = channel.id;
    els.channelBasicFields.classList.remove("hidden");
    els.channelTitle.textContent = t("channel.editTitle");
    els.channelSubmit.textContent = t("channel.save");
    els.channelPermissions.classList.add("hidden");
    els.chName.readOnly = false;
    els.chDesc.readOnly = false;
    els.chPass.readOnly = false;
    els.chLimit.readOnly = false;
    els.chRole.disabled = false;
    els.chParent.disabled = false;
    els.chName.value = channel.name;
    els.chDesc.value = channel.desc || "";
    els.chPass.value = "";
    els.chLimit.value = String(channel.maxUsers || 0);
    els.chRole.value = (channel.minRole || "user").toLowerCase();
    els.permLobby.checked = !channel.permissions?.canSpeak;
    els.permLobbyPermissions.checked = els.permLobby.checked;
    els.permCanSpeak.disabled = els.permLobby.checked;
    els.chParent.innerHTML = "";
    const noParent = document.createElement("option");
    noParent.value = "";
    noParent.textContent = t("channel.noParent");
    els.chParent.appendChild(noParent);
    for (const candidate of state.channels) {
        if (!candidate.parentId && candidate.id !== channel.id) {
            const option = document.createElement("option");
            option.value = String(candidate.id);
            option.textContent = candidate.name;
            els.chParent.appendChild(option);
        }
    }
    els.chParent.value = channel.parentId ? String(channel.parentId) : "";
    els.adminPanelModal.classList.add("hidden");
    els.channelModal.classList.remove("hidden");
}

function openChannelPermissionsModal(channel) {
    state.pendingPermissionChannelId = channel.id;
    state.pendingChannelEditId = null;
    els.channelBasicFields.classList.add("hidden");
    els.channelTitle.textContent = `${t("admin.permissions")}: ${channel.name}`;
    els.channelSubmit.textContent = t("channel.save");
    els.channelPermissions.classList.remove("hidden");
    els.chName.value = channel.name;
    els.chName.readOnly = true;
    els.chDesc.value = channel.desc || "";
    els.chDesc.readOnly = true;
    els.chPass.value = "";
    els.chPass.readOnly = true;
    els.chLimit.value = String(channel.maxUsers || 0);
    els.chLimit.readOnly = true;
    els.chRole.value = (channel.minRole || "user").toLowerCase();
    els.chRole.disabled = true;
    els.chParent.disabled = true;
    const permissions = channel.permissions || {
        canJoin: true,
        canSpeak: true,
        canChat: true,
        canMute: false,
        canMove: false,
        canManage: false,
    };
    els.permCanJoin.checked = permissions.canJoin;
    els.permCanSpeak.checked = permissions.canSpeak;
    els.permLobby.checked = !permissions.canSpeak;
    els.permLobbyPermissions.checked = !permissions.canSpeak;
    els.permCanSpeak.disabled = els.permLobby.checked;
    els.permCanChat.checked = permissions.canChat;
    els.permCanMute.checked = permissions.canMute;
    els.permCanMove.checked = permissions.canMove;
    els.permCanManage.checked = permissions.canManage;
    els.adminPanelModal.classList.add("hidden");
    els.channelModal.classList.remove("hidden");
}

function openChannelModal(parentId = null) {
    if (!state.connected || !hasPermission("createChannel")) return;
    state.pendingPermissionChannelId = null;
    state.pendingChannelEditId = null;
    els.channelBasicFields.classList.remove("hidden");
    els.channelTitle.textContent = t("modal.newChannelTitle");
    els.channelSubmit.textContent = t("btn.create");
    els.channelPermissions.classList.remove("hidden");
    els.chName.readOnly = false;
    els.chDesc.readOnly = false;
    els.chPass.readOnly = false;
    els.chLimit.readOnly = false;
    els.chRole.disabled = false;
    els.chParent.disabled = false;
    els.chName.value = "";
    els.chDesc.value = "";
    els.chPass.value = "";
    els.chLimit.value = "0";
    els.chRole.value = "user";
    els.chParent.innerHTML = "";
    const rootOption = document.createElement("option");
    rootOption.value = "";
    rootOption.textContent = t("channel.noParent");
    els.chParent.appendChild(rootOption);
    for (const channel of state.channels) {
        if (channel.parentId) continue;
        const option = document.createElement("option");
        option.value = String(channel.id);
        option.textContent = channel.name;
        els.chParent.appendChild(option);
    }
    els.chParent.value = parentId ? String(parentId) : "";
    els.permCanJoin.checked = true;
    els.permCanSpeak.checked = true;
    els.permLobby.checked = false;
    els.permLobbyPermissions.checked = false;
    els.permCanSpeak.disabled = false;
    els.permCanChat.checked = true;
    els.permCanMute.checked = false;
    els.permCanMove.checked = false;
    els.permCanManage.checked = false;
    els.channelModal.classList.remove("hidden");
    els.chName.focus();
}

function openModModal(mode, user) {
    if (!state.connected || !hasPermission(mode === "ban" ? "ban" : "kick") || !user || user.userId === state.userId) return;
    state.pendingModAction = { mode, userId: user.userId };
    els.kickTitle.textContent =
        mode === "ban"
            ? t("modal.banTitle", { nick: user.nick, id: user.userId })
            : t("modal.kickTitle", { nick: user.nick, id: user.userId });
    if (els.kickSubmitBtn) {
        els.kickSubmitBtn.textContent = mode === "ban" ? t("btn.banPermanent") : t("btn.kick");
    }
    els.kickReasonInput.value = "";
    els.kickModal.classList.remove("hidden");
    els.kickReasonInput.focus();
}

function moveUserToRoom(targetUserId, roomId) {
    if (!state.connected || !hasPermission("move")) return;
    invoke?.("move_user", { targetUserId, roomId }).catch((e) => pushLocalLog("err", String(e)));
}

function toggleMute() {
    state.muted = !state.muted;
    triggerSfx(state.muted ? "mute_on" : "mute_off");
    renderTopbar();
    renderDetails(true);
    invoke?.("set_mute", { muted: state.muted }).catch(() => { });
}

function toggleDeafen() {
    state.deafened = !state.deafened;
    triggerSfx(state.deafened ? "deafen_on" : "deafen_off");
    renderTopbar();
    renderDetails(true);
    invoke?.("set_deafen", { deafened: state.deafened }).catch(() => { });
}

/* ===== Własne menu kontekstowe ===== */
function hideContextMenu() {
    els.ctxMenu.classList.add("hidden");
    els.ctxMenu.innerHTML = "";
}

function showContextMenu(x, y, headerText, entries) {
    if (!entries || entries.length === 0) {
        hideContextMenu();
        return;
    }

    els.ctxMenu.innerHTML = "";
    if (headerText) {
        const head = document.createElement("div");
        head.className = "ctx-header";
        head.textContent = headerText;
        els.ctxMenu.appendChild(head);
    }

    for (const item of entries) {
        if (item.sep) {
            const sep = document.createElement("div");
            sep.className = "ctx-sep";
            els.ctxMenu.appendChild(sep);
            continue;
        }

        if (item.submenu) {
            const wrap = document.createElement("div");
            wrap.className = "ctx-sub-wrap";

            const trigger = document.createElement("button");
            trigger.type = "button";
            trigger.className = "ctx-item";
            const lbl = document.createElement("span");
            lbl.textContent = item.label;
            const arr = document.createElement("span");
            arr.textContent = "▸";
            trigger.append(lbl, arr);

            const sub = document.createElement("div");
            sub.className = "ctx-submenu";
            for (const subItem of item.submenu) {
                const sb = document.createElement("button");
                sb.type = "button";
                sb.className = "ctx-item" + (subItem.danger ? " danger" : "");
                sb.textContent = subItem.label;
                sb.disabled = Boolean(subItem.disabled);
                sb.addEventListener("click", (ev) => {
                    ev.stopPropagation();
                    hideContextMenu();
                    subItem.action?.();
                });
                sub.appendChild(sb);
            }

            wrap.append(trigger, sub);
            els.ctxMenu.appendChild(wrap);
            continue;
        }

        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "ctx-item" + (item.danger ? " danger" : "");
        btn.textContent = item.label;
        btn.disabled = Boolean(item.disabled);
        btn.addEventListener("click", (ev) => {
            ev.stopPropagation();
            hideContextMenu();
            item.action?.();
        });
        els.ctxMenu.appendChild(btn);
    }

    els.ctxMenu.classList.remove("hidden");
    const rect = els.ctxMenu.getBoundingClientRect();
    const posX = Math.max(8, Math.min(x, window.innerWidth - rect.width - 8));
    const posY = Math.max(8, Math.min(y, window.innerHeight - rect.height - 8));
    els.ctxMenu.style.left = `${posX}px`;
    els.ctxMenu.style.top = `${posY}px`;

    const flipSub = posX + rect.width + 190 > window.innerWidth;
    els.ctxMenu.querySelectorAll(".ctx-submenu").forEach((s) => {
        s.classList.toggle("flip-left", flipSub);
    });
}

function buildContextMenuForRow(kind, id) {
    if (kind === "server") {
        const items = [];
        if (state.connected) {
            if (state.fingerprint) {
                items.push({ label: t("ctx.pinTls"), action: pinCurrentServer });
                items.push({
                    label: t("ctx.copyTls"),
                    action: () => {
                        navigator.clipboard?.writeText(state.fingerprint);
                        pushLocalLog("ok", t("log.copiedTls"));
                    },
                });
            }
            if (!canOpenAdminPanel()) {
                items.push({ sep: true });
                items.push({ label: t("ctx.authorizeAdmin"), action: openAdminModal });
            } else {
                items.push({ sep: true });
                items.push({ label: t("admin.panelTitle"), action: openAdminPanel });
                if (hasPermission("createChannel")) items.push({ label: t("ctx.newChannel"), action: openChannelModal });
            }
            items.push({ sep: true });
            items.push({ label: t("topbar.disconnect"), danger: true, action: doDisconnect });
        } else {
            items.push({ label: t("ctx.connectServer"), action: () => doConnect() });
        }
        return { title: state.connected ? (state.serverName || state.serverAddr) : t("details.kindServer"), items };
    }

    if (kind === "channel") {
        const ch = getChannel(id);
        if (!ch) return null;
        const items = [];
        if (ch.id !== state.roomId) {
            items.push({ label: t("ctx.joinChannel"), action: () => requestSwitchRoom(ch) });
        }
        items.push({
            label: t("ctx.copyChannelId", { id: ch.id }),
            action: () => {
                navigator.clipboard?.writeText(String(ch.id));
                pushLocalLog("info", t("log.copiedChannelId", { id: ch.id }));
            },
        });
        if (hasPermission("editChannel") || hasPermission("createChannel") || hasPermission("deleteChannel")) {
            items.push({ sep: true });
            if (hasPermission("editChannel")) {
                items.push({ label: t("admin.edit"), action: () => openChannelEditModal(ch) });
            }
            if (hasPermission("createChannel")) {
                items.push({ label: t("ctx.newChannel"), action: openChannelModal });
                items.push({ label: t("channel.newSubchannel"), action: () => openChannelModal(ch.id) });
            }
            if (!ch.isDefault && hasPermission("deleteChannel")) {
                items.push({
                    label: t("btn.deleteChannel"),
                    danger: true,
                    action: () => {
                        if (!window.confirm(t("admin.confirmDeleteChannel", { name: ch.name }))) return;
                        invoke?.("delete_channel", { roomId: ch.id }).catch((e) =>
                            pushLocalLog("err", String(e))
                        );
                        state.selected = { kind: "channel", id: 1 };
                        renderDetails(true);
                    },
                });
            }
        }
        return { title: ch.name, items };
    }

    if (kind === "self") {
        const items = [
            { label: state.muted ? t("ctx.unmuteMic") : t("ctx.muteMic"), action: toggleMute },
            { label: state.deafened ? t("ctx.undeafen") : t("ctx.deafen"), action: toggleDeafen },
            { label: t("profile.edit"), action: openProfileModal },
            { label: t("social.title"), action: openSocialModal },
            { label: t("ctx.audioSettings"), action: openSettingsModal },
        ];
        if (!state.isAdmin) {
            items.push({ sep: true });
            items.push({ label: t("ctx.authorizeAdmin"), action: openAdminModal });
        }
        return { title: `${state.nick} (${t("user.you")})`, items };
    }

    if (kind === "peer") {
        const u = getUser(id);
        if (!u) return null;
        const currentGain = state.savedGains.get(u.userId) ?? 1.0;
        const items = [];
        if (hasPermission("poke")) {
            items.push({
                label: t("ctx.poke"),
                action: () => {
                    if (isBlocked(u.identityId)) {
                        pushLocalLog("info", t("social.blockedNotice"));
                        return;
                    }
                    window.pokeUser?.(u.userId, u.nick);
                },
            });
        }
        if (items.length) items.push({ sep: true });
        items.push(
            currentGain > 0
                ? { label: t("ctx.muteLocal"), action: () => setPeerGain(u.userId, 0) }
                : { label: t("ctx.resetVolume"), action: () => setPeerGain(u.userId, 1.0) },
            findFriend(u.identityId)
                ? { label: t("social.removeFriend"), action: () => {
                    state.friends = state.friends.filter((item) => item.identityId !== u.identityId);
                    saveSocialLists();
                } }
                : { label: t("social.addFriend"), action: () => addFriend(u) },
            isBlocked(u.identityId)
                ? { label: t("social.unblockUser"), action: () => toggleBlocked(u) }
                : { label: t("social.block"), danger: true, action: () => toggleBlocked(u) },
        );

        if (["mute", "deafen", "warn", "timeout", "move", "kick", "ban"].some(hasPermission)) {
            items.push({ sep: true });
            if (hasPermission("mute")) items.push({
                label: u.muted ? t("ctx.unmuteUser") : t("ctx.muteUser"),
                action: () => invoke?.("set_user_muted", {
                    targetUserId: u.userId,
                    muted: !u.muted,
                    reason: t("moderation.micReason"),
                }),
            });
            if (hasPermission("deafen")) items.push({
                label: u.deafened ? t("ctx.undeafenUser") : t("ctx.deafenUser"),
                action: () => invoke?.("set_user_deafened", {
                    targetUserId: u.userId,
                    deafened: !u.deafened,
                    reason: t("moderation.audioReason"),
                }),
            });
            if (hasPermission("warn")) items.push({
                label: t("ctx.warnUser"),
                action: () => {
                    const reason = window.prompt(t("moderation.warnPrompt"), "")?.trim();
                    if (reason) invoke?.("warn_user", { targetUserId: u.userId, reason });
                },
            });
            if (hasPermission("timeout")) items.push({
                label: t("ctx.timeoutUser"),
                action: () => {
                    const reason = window.prompt(t("moderation.timeoutPrompt"), "")?.trim();
                    if (reason) invoke?.("timeout_user", { targetUserId: u.userId, durationSecs: 600, reason });
                },
            });
            const moveTargets = state.channels
                .filter((c) => c.id !== u.roomId)
                .map((c) => ({
                    label: `${c.hasPassword ? "🔒 " : "# "}${c.name}`,
                    action: () => moveUserToRoom(u.userId, c.id),
                }));
            if (hasPermission("move") && moveTargets.length > 0) {
                items.push({ label: t("ctx.moveToChannel"), submenu: moveTargets });
            }
            if (hasPermission("kick")) items.push({
                label: t("ctx.kickFromServer"),
                danger: true,
                action: () => openModModal("kick", u),
            });
            if (hasPermission("ban")) {
                items.push({
                    label: t("ctx.banFromServer"),
                    danger: true,
                    action: () => openModModal("ban", u),
                });
            }
        }

        if (state.role === "owner" && u.userId !== state.userId) {
            items.push({
                label: t("details.role"),
                submenu: [
                    ...["user", "moderator", "administrator"].map((role) => ({
                        label: (u.role || "user") === role ? `✓ ${roleLabel(role)}` : roleLabel(role),
                        action: () => {
                            invoke?.("set_user_role", { targetUserId: u.userId, role })
                                .catch((e) => pushLocalLog("err", String(e)));
                        },
                    })),
                ],
            });
        }

        const badgeRole = u.role || (u.isAdmin ? "administrator" : "user");
        return { title: `${u.nick} · ${roleLabel(badgeRole)}`, items };
    }

    return null;
}

document.addEventListener("contextmenu", (e) => {
    if (e.target.closest("input, textarea")) return;
    const selText = window.getSelection?.()?.toString();
    if (selText && selText.length > 0 && e.target.closest(".log-list, .kv-v")) return;

    e.preventDefault();

    const row = e.target.closest("#channel-tree .tree-row");
    if (!row) {
        hideContextMenu();
        return;
    }

    const kind = row.dataset.selKind;
    const id = Number(row.dataset.selId);
    state.selected = { kind, id };
    state.deleteConfirmRoom = null;
    applySelectionClasses();
    renderDetails(true);

    const built = buildContextMenuForRow(kind, id);
    if (built) {
        showContextMenu(e.clientX, e.clientY, built.title, built.items);
    } else {
        hideContextMenu();
    }
});

document.addEventListener("click", (e) => {
    if (!e.target.closest("#ctx-menu")) hideContextMenu();
});
window.addEventListener("blur", hideContextMenu);
window.addEventListener("resize", hideContextMenu);

/* ===== Renderowanie interfejsu ===== */
function renderTopbar() {
    const locked = state.connected || state.connecting;
    els.serverInput.disabled = locked;
    els.nickInput.disabled = locked;
    els.favStarBtn.classList.toggle("starred", Boolean(findFavorite(els.serverInput.value)));
    els.favStarBtn.textContent = findFavorite(els.serverInput.value) ? "★" : "☆";

    if (state.connected) {
        els.connectBtn.textContent = t("topbar.disconnect");
        els.connectBtn.className = "btn btn-danger";
    } else if (state.connecting) {
        els.connectBtn.textContent = t("topbar.connecting");
        els.connectBtn.className = "btn btn-subtle";
    } else {
        els.connectBtn.textContent = t("topbar.connect");
        els.connectBtn.className = "btn btn-accent";
    }

    els.adminBtn.classList.toggle("hidden", !state.connected);
    els.adminBtn.classList.toggle("admin-granted", state.isAdmin);
    els.adminBtnLabel.textContent = state.isAdmin ? `${t("topbar.admin")} ✓` : t("topbar.admin");
    els.adminBtn.title = state.isAdmin
        ? t("status.adminActive")
        : t("topbar.adminTitle");

    els.muteBtn.classList.toggle("active", state.muted);
    els.deafenBtn.classList.toggle("active", state.deafened);
    els.muteBtn.setAttribute("aria-pressed", String(state.muted));
    els.deafenBtn.setAttribute("aria-pressed", String(state.deafened));
    els.muteBtnLabel.textContent = state.muted ? t("topbar.unmute") : t("topbar.mute");
    els.deafenBtnLabel.textContent = state.deafened ? t("topbar.undeafen") : t("topbar.deafen");
    els.muteBtn.title = state.muted ? t("topbar.unmuteTitle") : t("topbar.muteTitle");
    els.deafenBtn.title = state.deafened ? t("topbar.undeafenTitle") : t("topbar.deafenTitle");
    els.muteBtn.setAttribute("aria-label", els.muteBtn.title);
    els.deafenBtn.setAttribute("aria-label", els.deafenBtn.title);
    els.newChannelBtn.classList.toggle("hidden", !state.connected || !hasPermission("createChannel"));
    const channel = getChannel(state.roomId);
    const channelChatBlocked = state.activeTab !== "server" && channel?.permissions?.canChat === false
        && state.role !== "administrator" && state.role !== "owner";
    const chatBlocked = state.connected && (!hasPermission("chat") || channelChatBlocked);
    els.chatInput.disabled = chatBlocked;
    els.chatForm.querySelector("button[type='submit']").disabled = chatBlocked;
    els.attachBtn.disabled = chatBlocked || (state.connected && !hasPermission("sendImages"));
    els.treePill.textContent = state.connected ? t("tree.online") : t("tree.offline");
    els.treePill.className = state.connected ? "pill pill-on" : "pill pill-off";

    els.statusDot.classList.toggle("online", state.connected);
    els.statusText.textContent = state.connected
        ? `${t("status.connected", { server: state.serverAddr, nick: state.nick })}${state.isAdmin ? ` [${t("topbar.admin")}]` : ""}`
        : state.connecting
            ? t("status.connectingTo", { server: els.serverInput.value })
            : t("status.disconnected");

    els.txModeChip.textContent = state.audio.pttEnabled
        ? `PTT: ${vkLabel(state.audio.pttVkey)}`
        : state.audio.noiseSuppression
            ? "VAD + NS"
            : "VAD";
    els.txModeChip.classList.toggle(
        "tx-live",
        state.connected && state.micSpeaking && !state.muted && !state.deafened
    );

    const fav = state.connected ? findFavorite(state.serverAddr) : null;
    els.tlsChip.textContent =
        state.connected && fav?.fingerprint === state.fingerprint
            ? `${t("status.tlsPinned")} · ${state.rttMs} ms · ${state.packetLossPct.toFixed(1)}%`
            : state.connected
                ? `QUIC · TLS 1.3 · ${state.rttMs} ms · ${state.packetLossPct.toFixed(1)}%`
                : "QUIC · TLS 1.3";

    els.tabEvents.classList.toggle("active", state.activeTab === "events");
    els.tabServer.classList.toggle("active", state.activeTab === "server");
    els.tabChannel.classList.toggle("active", state.activeTab === "channel");
    els.tabChannel.textContent = state.connected && channel
        ? `# ${channel.name}`
        : t("tab.channelChat");
    els.tabChannel.title = state.connected && channel
        ? `${t("tab.channelChat")}: ${channel.name}`
        : t("tab.channelChat");
    els.chatInput.placeholder =
        state.activeTab === "server"
            ? t("chat.placeholderServer")
            : state.connected && channel
                ? t("chat.placeholderChannelName", { channel: channel.name })
                : t("chat.placeholderChannel");
}

function treeSignature() {
    return JSON.stringify([
        state.connected,
        state.serverAddr,
        state.roomId,
        state.userId,
        state.isAdmin,
        state.role,
        state.channels,
        state.users,
    ]);
}

function canViewChannelMembers(channel) {
    const ranks = { user: 0, moderator: 1, administrator: 2, owner: 3 };
    return (ranks[state.role] ?? 0) >= (ranks[channel.minRole] ?? 0)
        || (channel.allowedGroups || []).some((id) => (state.userGroups || []).includes(id));
}

function hasHiddenChannelMembers() {
    return state.channels.some((channel) => !canViewChannelMembers(channel));
}

function applySelectionClasses() {
    els.tree.querySelectorAll(".tree-row").forEach((el) => {
        const active =
            el.dataset.selKind === state.selected.kind &&
            Number(el.dataset.selId) === Number(state.selected.id);
        el.classList.toggle("selected", active);
    });
}

function renderTree(force = false) {
    const sig = treeSignature();
    if (!force && sig === state.lastTreeSig) {
        applySelectionClasses();
        updateSpeakingIndicators();
        return;
    }
    state.lastTreeSig = sig;
    els.tree.innerHTML = "";

    const serverRow = document.createElement("div");
    serverRow.className = "tree-row tree-server";
    serverRow.dataset.selKind = "server";
    serverRow.dataset.selId = "0";
    serverRow.innerHTML =
        '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2">' +
        '<rect x="3" y="4" width="18" height="6" rx="1.5"/>' +
        '<rect x="3" y="14" width="18" height="6" rx="1.5"/></svg>';
    const sLbl = document.createElement("span");
    sLbl.className = "row-label";
    const slotStr = hasHiddenChannelMembers()
        ? ` (${t("tree.visibleUsers", { count: state.users.length })})`
        : state.maxClients > 0 ? ` (${state.users.length}/${state.maxClients})` : ` (${state.users.length})`;
    sLbl.textContent = state.connected ? `${state.serverName || state.serverAddr}${slotStr}` : t("tree.offline");
    serverRow.appendChild(sLbl);
    serverRow.addEventListener("click", () => {
        state.selected = { kind: "server", id: 0 };
        state.deleteConfirmRoom = null;
        applySelectionClasses();
        renderDetails(true);
    });
    els.tree.appendChild(serverRow);

    if (!state.connected) return;

    for (const ch of channelsInTreeOrder(state.channels)) {
        const members = state.users.filter((u) => u.roomId === ch.id);
        const isCurrent = ch.id === state.roomId;

        const row = document.createElement("div");
        row.className = "tree-row tree-channel" + (isCurrent ? " active-room" : "");
        row.dataset.selKind = "channel";
        row.dataset.selId = String(ch.id);
        if (ch.parentId) {
            row.style.paddingLeft = "34px";
            row.classList.add("tree-subchannel");
        }

        const icon = document.createElement("span");
        icon.textContent = ch.hasPassword ? "🔒" : "#";
        icon.style.opacity = "0.75";
        icon.style.width = "16px";
        icon.style.textAlign = "center";

        const lbl = document.createElement("span");
        lbl.className = "row-label";
        lbl.textContent = ch.name;

        const meta = document.createElement("span");
        meta.className = "ch-meta";

        if (!isCurrent) {

        }

        const chip = document.createElement("span");
        chip.className = "count-chip";
        chip.textContent = canViewChannelMembers(ch)
            ? ch.maxUsers > 0 ? `${members.length}/${ch.maxUsers}` : String(members.length)
            : "—";
        if (!canViewChannelMembers(ch)) chip.title = t("channel.membersHidden");
        meta.appendChild(chip);

        row.append(icon, lbl, meta);
        row.addEventListener("click", () => {
            state.selected = { kind: "channel", id: ch.id };
            state.deleteConfirmRoom = null;
            applySelectionClasses();
            renderDetails(true);
        });
        row.addEventListener("dblclick", () => {
            if (!isCurrent) requestSwitchRoom(ch);
        });
        els.tree.appendChild(row);

        for (const u of members) {
            const isSelf = u.userId === state.userId;
            const uRow = document.createElement("div");
            uRow.className = "tree-row tree-user" + (isSelf ? " self" : "");
            uRow.dataset.selKind = isSelf ? "self" : "peer";
            uRow.dataset.selId = String(u.userId);

            const av = document.createElement("span");
            av.className = "avatar-dot" + (u.muted || u.deafened ? " muted" : "");
            av.dataset.userDot = String(u.userId);
            applyAvatarElement(av, u.nick, u.identityId || u.nick, isSelf ? state.selfAvatar : "");

            const uLbl = document.createElement("span");
            uLbl.className = "row-label";
            uLbl.textContent = u.nick;

            const badges = document.createElement("span");
            badges.className = "row-badges";
            const roleBadge = createRoleBadge(u);
            if (roleBadge) badges.appendChild(roleBadge);
            const statusTxt = u.deafened ? t("user.deafenedShort") : u.muted ? t("user.mutedShort") : isSelf ? t("user.you") : "";
            if (statusTxt) {
                const tag = document.createElement("span");
                tag.className = "row-tag";
                tag.textContent = statusTxt;
                badges.appendChild(tag);
            }

            uRow.append(av, uLbl, badges);
            uRow.addEventListener("click", () => {
                state.selected = { kind: isSelf ? "self" : "peer", id: u.userId };
                state.deleteConfirmRoom = null;
                applySelectionClasses();
                renderDetails(true);
            });
            els.tree.appendChild(uRow);
        }
    }

    applySelectionClasses();
    updateSpeakingIndicators();
}

function updateSpeakingIndicators() {
    els.tree.querySelectorAll("[data-user-dot]").forEach((dot) => {
        const uid = Number(dot.dataset.userDot);
        let speaking = false;
        if (uid === state.userId) {
            speaking = state.micSpeaking && !state.muted && !state.deafened;
        } else {
            const p = state.peerLevels.get(uid);
            const u = getUser(uid);
            speaking = Boolean(p?.speaking && u?.roomId === state.roomId && !u?.muted && !u?.deafened);
        }
        dot.classList.toggle("speaking", speaking);
    });

    const micBarPct = state.muted || state.deafened ? 0 : levelToPct(state.micLevel);
    const selfFill = document.getElementById("self-meter-fill");
    if (selfFill) selfFill.style.width = `${micBarPct}%`;

    const selfAv = document.getElementById("detail-self-avatar");
    if (selfAv) {
        selfAv.classList.toggle("speaking", state.micSpeaking && !state.muted && !state.deafened);
    }
    const peerFill = document.getElementById("peer-meter-fill");
    if (peerFill && state.selected.kind === "peer") {
        const p = state.peerLevels.get(state.selected.id);
        peerFill.style.width = `${levelToPct(p?.level)}%`;
    }
    const peerAv = document.getElementById("detail-peer-avatar");
    if (peerAv && state.selected.kind === "peer") {
        const p = state.peerLevels.get(state.selected.id);
        peerAv.classList.toggle("speaking", Boolean(p?.speaking));
    }
}

function kvRow(grid, key, val, extraClass = "") {
    const k = document.createElement("div");
    k.className = "kv-k";
    k.textContent = key;
    const v = document.createElement("div");
    v.className = "kv-v " + extraClass;
    v.textContent = val;
    grid.append(k, v);
}

function detailSignature() {
    const sel = state.selected;
    const permissions = JSON.stringify(state.effectivePermissions);
    if (sel.kind === "server") {
        return `srv:${state.connected}:${state.isAdmin}:${state.role}:${state.userGroups}:${permissions}:${state.serverAddr}:${state.fingerprint}:${state.users.length}:${JSON.stringify(state.channels)}`;
    }
    if (sel.kind === "channel") {
        const ch = getChannel(sel.id);
        const cnt = state.users.filter((u) => u.roomId === sel.id).length;
        return `ch:${sel.id}:${state.roomId}:${state.isAdmin}:${state.role}:${permissions}:${cnt}:${JSON.stringify(ch)}:${state.deleteConfirmRoom}`;
    }
    if (sel.kind === "self") {
        return `self:${state.nick}:${state.identityId}:${state.isAdmin}:${state.role}:${state.userGroups}:${permissions}:${state.roomId}:${state.muted}:${state.deafened}:${state.audio.pttEnabled}:${state.audio.pttVkey}:${state.audio.noiseSuppression}`;
    }
    if (sel.kind === "peer") {
        const u = getUser(sel.id);
        return `peer:${sel.id}:${state.isAdmin}:${permissions}:${u?.role}:${u?.groups}:${u?.nick}:${u?.identityId}:${u?.isAdmin}:${u?.roomId}:${u?.muted}:${u?.deafened}:${state.roomId}:${state.channels.length}`;
    }
    return "none";
}

function renderDetails(force = false) {
    const sig = detailSignature();
    if (!force && sig === state.lastDetailSig) {
        updateSpeakingIndicators();
        return;
    }
    state.lastDetailSig = sig;
    els.detailBody.innerHTML = "";

    const sel = state.selected;
    const card = document.createElement("div");
    card.className = "detail-card";

    if (sel.kind === "server") {
        els.detailKind.textContent = t("details.kindServer");
        const head = document.createElement("div");
        head.className = "detail-head";
        head.innerHTML = '<div class="detail-avatar">TLS</div>';
        const meta = document.createElement("div");
        const h = document.createElement("h2");
        h.className = "detail-title";
        h.textContent = state.connected ? (state.serverName || state.serverAddr) : "SquadTalk";
        const s = document.createElement("p");
        s.className = "detail-sub";
        s.textContent = state.connected
            ? t("details.securedBy")
            : t("details.offlineSub");
        meta.append(h, s);
        head.appendChild(meta);
        card.appendChild(head);

        const grid = document.createElement("div");
        grid.className = "kv-grid";
        kvRow(grid, t("details.status"), state.connected ? t("tree.online") : t("tree.offline"));
        kvRow(grid, t("details.codec"), t("details.codecAuto"));
        if (state.connected) {
            kvRow(grid, t("details.yourRole"), roleLabel(state.role));
            if (state.userGroups?.length) kvRow(grid, t("groups.title"), groupNames(state.userGroups));
            kvRow(grid, t(hasHiddenChannelMembers() ? "details.usersVisible" : "details.usersOnline"), hasHiddenChannelMembers()
                ? String(state.users.length)
                : state.maxClients > 0 ? `${state.users.length} / ${state.maxClients}` : String(state.users.length));
            if (state.serverInfo) kvRow(grid, t("details.info"), state.serverInfo);
            kvRow(grid, t("details.channelsCount"), String(state.channels.length));
        }
        card.appendChild(grid);

        if (state.connected) {
            const actions = document.createElement("div");
            actions.className = "detail-actions";

            if (state.fingerprint) {
                const pinBtn = document.createElement("button");
                pinBtn.type = "button";
                pinBtn.className = "btn btn-accent";
                pinBtn.textContent = t("btn.pinFavorite");
                pinBtn.addEventListener("click", pinCurrentServer);
                actions.appendChild(pinBtn);
            }

            if (!state.isAdmin) {
                const admBtn = document.createElement("button");
                admBtn.type = "button";
                admBtn.className = "btn btn-subtle";
                admBtn.textContent = t("btn.authorizeAdmin");
                admBtn.addEventListener("click", openAdminModal);
                actions.appendChild(admBtn);
            }
            card.appendChild(actions);
        }

        els.detailBody.appendChild(card);
        if (!state.connected) {
            const hint = document.createElement("div");
            hint.className = "hint-box";
            hint.textContent =
                t("details.offlineHint");
            els.detailBody.appendChild(hint);
        }
        return;
    }

    if (sel.kind === "channel") {
        const ch = getChannel(sel.id);
        if (!ch) {
            state.selected = { kind: "server", id: 0 };
            renderDetails(true);
            return;
        }
        const members = state.users.filter((u) => u.roomId === ch.id);
        const isCurrent = ch.id === state.roomId;

        els.detailKind.textContent = t("details.kindChannel");
        const head = document.createElement("div");
        head.className = "detail-head";
        const av = document.createElement("div");
        av.className = "detail-avatar";
        av.textContent = ch.hasPassword ? "🔒" : "#";
        const meta = document.createElement("div");
        const h = document.createElement("h2");
        h.className = "detail-title";
        h.textContent = ch.name;
        const s = document.createElement("p");
        s.className = "detail-sub";
        s.textContent = ch.desc || t("details.voiceChannel");
        meta.append(h, s);
        head.append(av, meta);
        card.appendChild(head);

        const grid = document.createElement("div");
        grid.className = "kv-grid";
        kvRow(grid, t("details.channelId"), String(ch.id));
        kvRow(grid, t("details.passwordProtected"), ch.hasPassword ? t("details.yes") : t("details.no"));
        const restricted = ch.minRole && ch.minRole !== "user";
        const audience = restricted ? [t("admin.fromRole", { role: roleLabel(ch.minRole) })] : [t("channel.roleAll")];
        if (restricted && ch.allowedGroups?.length) audience.push(`${t("groups.title")}: ${groupNames(ch.allowedGroups)}`);
        kvRow(grid, t("details.whoSeesMembers"), audience.join(" · "));
        kvRow(
            grid,
            t("details.members"),
            canViewChannelMembers(ch)
                ? ch.maxUsers > 0 ? `${members.length} / ${ch.maxUsers}` : String(members.length)
                : t("channel.membersHidden")
        );
        kvRow(grid, t("details.codec"), t("details.codecVoice"));
        card.appendChild(grid);

        const actions = document.createElement("div");
        actions.className = "detail-actions";
        if (!isCurrent) {
            const joinBtn = document.createElement("button");
            joinBtn.type = "button";
            joinBtn.className = "btn btn-accent";
            joinBtn.textContent = t("btn.joinChannel");
            joinBtn.addEventListener("click", () => requestSwitchRoom(ch));
            actions.appendChild(joinBtn);
        }
        if (hasPermission("deleteChannel") && !ch.isDefault) {
            const delBtn = document.createElement("button");
            delBtn.type = "button";
            delBtn.className = state.deleteConfirmRoom === ch.id ? "btn btn-danger" : "btn btn-subtle";
            delBtn.textContent =
                state.deleteConfirmRoom === ch.id ? t("btn.confirmDelete") : t("btn.deleteChannel");
            delBtn.addEventListener("click", () => {
                if (state.deleteConfirmRoom !== ch.id) {
                    state.deleteConfirmRoom = ch.id;
                    renderDetails(true);
                    return;
                }
                state.deleteConfirmRoom = null;
                invoke?.("delete_channel", { roomId: ch.id }).catch((e) => pushLocalLog("err", String(e)));
                state.selected = { kind: "channel", id: 1 };
                renderDetails(true);
            });
            actions.appendChild(delBtn);
        }
        if (actions.childNodes.length > 0) card.appendChild(actions);
        els.detailBody.appendChild(card);
        return;
    }

    if (sel.kind === "self") {
        els.detailKind.textContent = t("details.yourProfile");
        const head = document.createElement("div");
        head.className = "detail-head";
        const av = document.createElement("div");
        av.id = "detail-self-avatar";
        av.className = "detail-avatar";
        applyAvatarElement(av, state.nick, state.identityId || state.nick, state.selfAvatar);
        const meta = document.createElement("div");
        const h = document.createElement("h2");
        h.className = "detail-title";
        h.textContent = state.nick;
        const selfBadge = createRoleBadge({ role: state.role, isAdmin: state.isAdmin });
        if (selfBadge) h.appendChild(selfBadge);
        const s = document.createElement("p");
        s.className = "detail-sub";
        const statusKey = {
            online: "profile.available",
            away: "profile.away",
            busy: "profile.busy",
            offline: "profile.offline",
        }[state.profile.status || "online"];
        s.textContent = `${t(statusKey || "profile.available")} · ID #${state.userId} · ${getChannel(state.roomId)?.name || ""}`;
        meta.append(h, s);
        head.append(av, meta);
        card.appendChild(head);

        const grid = document.createElement("div");
        grid.className = "kv-grid";
        kvRow(grid, t("profile.status"), state.profile.status || "online");
        kvRow(grid, t("profile.bio"), state.profile.bio || t("profile.bioEmpty"));
        kvRow(grid, t("details.role"), roleLabel(state.role));
        if (state.userGroups?.length) kvRow(grid, t("groups.title"), groupNames(state.userGroups));
        kvRow(
            grid,
            t("audio.txMode"),
            state.audio.pttEnabled
                ? `${t("audio.ptt")} (${vkLabel(state.audio.pttVkey)})`
                : t("audio.vad")
        );
        kvRow(grid, t("details.noiseSuppression"), state.audio.noiseSuppression ? t("status.enabledNs") : t("status.disabled"));
        kvRow(
            grid,
            t("details.audioStatus"),
            state.deafened ? t("user.deafened") : state.muted ? t("user.muted") : t("user.active")
        );
        const kLvl = document.createElement("div");
        kLvl.className = "kv-k";
        kLvl.textContent = t("details.micLevel");
        const vLvl = document.createElement("div");
        vLvl.className = "kv-v";
        vLvl.innerHTML = '<div class="meter"><div id="self-meter-fill" class="meter-fill"></div></div>';
        grid.append(kLvl, vLvl);
        card.appendChild(grid);

        const actions = document.createElement("div");
        actions.className = "detail-actions";
        const setBtn = document.createElement("button");
        setBtn.type = "button";
        setBtn.className = "btn btn-subtle";
        setBtn.textContent = t("btn.audioSettings");
        setBtn.addEventListener("click", openSettingsModal);
        actions.appendChild(setBtn);

        const profileBtn = document.createElement("button");
        profileBtn.type = "button";
        profileBtn.className = "btn btn-subtle";
        profileBtn.textContent = t("profile.edit");
        profileBtn.addEventListener("click", openProfileModal);
        actions.appendChild(profileBtn);

        const socialBtn = document.createElement("button");
        socialBtn.type = "button";
        socialBtn.className = "btn btn-subtle";
        socialBtn.textContent = t("social.manage");
        socialBtn.addEventListener("click", openSocialModal);
        actions.appendChild(socialBtn);

        const avBtn = document.createElement("button");
        avBtn.type = "button";
        avBtn.className = "btn btn-subtle";
        avBtn.textContent = t("btn.changeAvatar");
        avBtn.addEventListener("click", pickSelfAvatar);
        actions.appendChild(avBtn);

        if (state.selfAvatar) {
            const rmAvBtn = document.createElement("button");
            rmAvBtn.type = "button";
            rmAvBtn.className = "btn btn-subtle";
            rmAvBtn.textContent = t("btn.removeAvatar");
            rmAvBtn.addEventListener("click", () => {
                localStorage.removeItem(AVATAR_KEY);
                state.selfAvatar = "";
                state.lastTreeSig = "";
                state.lastDetailSig = "";
                renderTree(true);
                renderDetails(true);
            });
            actions.appendChild(rmAvBtn);
        }

        if (!state.isAdmin) {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "btn btn-subtle";
            btn.textContent = t("btn.authorizeAdmin");
            btn.addEventListener("click", openAdminModal);
            actions.appendChild(btn);
        }
        card.appendChild(actions);

        els.detailBody.appendChild(card);
        updateSpeakingIndicators();
        return;
    }

    if (sel.kind === "peer") {
        const u = getUser(sel.id);
        if (!u) {
            state.selected = { kind: "channel", id: state.roomId };
            renderDetails(true);
            return;
        }
        const ch = getChannel(u.roomId);
        const sameRoom = u.roomId === state.roomId;

        els.detailKind.textContent = t("details.kindUser");
        const head = document.createElement("div");
        head.className = "detail-head";
        const av = document.createElement("div");
        av.id = "detail-peer-avatar";
        av.className = "detail-avatar";
        applyAvatarElement(av, u.nick, u.identityId || u.nick, "");
        const meta = document.createElement("div");
        const h = document.createElement("h2");
        h.className = "detail-title";
        h.textContent = u.nick;
        const peerBadge = createRoleBadge(u);
        if (peerBadge) h.appendChild(peerBadge);
        const s = document.createElement("p");
        s.className = "detail-sub";
        s.textContent = `ID #${u.userId} · ${ch?.name || ""}`;
        meta.append(h, s);
        head.append(av, meta);
        card.appendChild(head);

        const grid = document.createElement("div");
        grid.className = "kv-grid";
        kvRow(grid, t("details.role"), roleLabel(u.role || (u.isAdmin ? "administrator" : "user")));
        if (u.groups?.length) kvRow(grid, t("groups.title"), groupNames(u.groups));

        kvRow(
            grid,
            t("details.status"),
            u.deafened ? t("user.deafened") : u.muted ? t("user.muted") : t("user.active")
        );

        if (sameRoom) {
            const kLvl = document.createElement("div");
            kLvl.className = "kv-k";
            kLvl.textContent = t("details.voiceLevel");
            const vLvl = document.createElement("div");
            vLvl.className = "kv-v";
            vLvl.innerHTML = '<div class="meter"><div id="peer-meter-fill" class="meter-fill"></div></div>';
            grid.append(kLvl, vLvl);

            const kGain = document.createElement("div");
            kGain.className = "kv-k";
            kGain.textContent = t("details.localVolume");
            const vGain = document.createElement("div");
            vGain.className = "kv-v";
            const row = document.createElement("div");
            row.className = "gain-row";

            const slider = document.createElement("input");
            slider.type = "range";
            slider.min = "0";
            slider.max = "200";
            slider.step = "5";
            const pct = Math.round((state.savedGains.get(u.userId) ?? 1.0) * 100);
            slider.value = String(pct);

            const pctLbl = document.createElement("span");
            pctLbl.className = "gain-pct";
            pctLbl.textContent = `${pct}%`;

            slider.addEventListener("input", () => {
                const val = Number(slider.value);
                const gain = val / 100;
                state.savedGains.set(u.userId, gain);
                pctLbl.textContent = `${val}%`;
                invoke?.("set_peer_gain", { senderId: u.userId, gain }).catch(() => { });
            });

            row.append(slider, pctLbl);
            vGain.appendChild(row);
            grid.append(kGain, vGain);
        }

        card.appendChild(grid);

        const socialActions = document.createElement("div");
        socialActions.className = "detail-actions";
        const friendBtn = document.createElement("button");
        friendBtn.type = "button";
        friendBtn.className = "btn btn-subtle";
        if (findFriend(u.identityId)) {
            friendBtn.textContent = t("social.removeFriend");
            friendBtn.addEventListener("click", () => {
                state.friends = state.friends.filter((item) => item.identityId !== u.identityId);
                saveSocialLists();
                renderDetails(true);
            });
        } else {
            friendBtn.textContent = t("social.addFriend");
            friendBtn.addEventListener("click", () => {
                addFriend(u);
                renderDetails(true);
            });
        }
        const blockedBtn = document.createElement("button");
        blockedBtn.type = "button";
        blockedBtn.className = isBlocked(u.identityId) ? "btn btn-subtle" : "btn btn-danger";
        blockedBtn.textContent = isBlocked(u.identityId) ? t("social.unblock") : t("social.block");
        blockedBtn.addEventListener("click", () => {
            toggleBlocked(u);
            renderDetails(true);
        });
        socialActions.append(friendBtn, blockedBtn);
        card.appendChild(socialActions);

        if (["move", "kick", "ban"].some(hasPermission)) {
            const actions = document.createElement("div");
            actions.className = "detail-actions";

            const others = state.channels.filter((c) => c.id !== u.roomId);
            if (hasPermission("move") && others.length > 0) {
                const select = document.createElement("select");
                select.className = "ts-select";
                for (const c of others) {
                    const opt = document.createElement("option");
                    opt.value = String(c.id);
                    opt.textContent = c.name;
                    select.appendChild(opt);
                }
                const moveBtn = document.createElement("button");
                moveBtn.type = "button";
                moveBtn.className = "btn btn-subtle";
                moveBtn.textContent = t("btn.move");
                moveBtn.addEventListener("click", () => {
                    moveUserToRoom(u.userId, Number(select.value));
                });
                actions.append(select, moveBtn);
            }

            const kickBtn = document.createElement("button");
            kickBtn.type = "button";
            kickBtn.className = "btn btn-subtle";
            kickBtn.textContent = t("btn.kickDots");
            kickBtn.addEventListener("click", () => openModModal("kick", u));

            const banBtn = document.createElement("button");
            banBtn.type = "button";
            banBtn.className = "btn btn-danger";
            banBtn.textContent = t("btn.banDots");
            banBtn.addEventListener("click", () => openModModal("ban", u));

            if (hasPermission("kick")) actions.appendChild(kickBtn);
            if (hasPermission("ban")) actions.appendChild(banBtn);
            card.appendChild(actions);
        }

        els.detailBody.appendChild(card);
        updateSpeakingIndicators();
    }
}

function renderBottom() {
    const wasAtBottom =
        els.logScroll.scrollHeight - els.logScroll.scrollTop - els.logScroll.clientHeight < 60;
    els.logList.innerHTML = "";

    if (state.activeTab === "events") {
        for (const item of state.logs) {
            const row = document.createElement("div");
            row.className = `log-row ${item.kind}`;
            const badge = document.createElement("span");
            badge.className = "log-badge";
            const time = document.createElement("span");
            time.className = "log-time";
            time.textContent = item.time;
            const text = document.createElement("span");
            text.className = "log-text";
            text.textContent = item.text;
            row.append(badge, time, text);
            els.logList.appendChild(row);
        }
    } else {
        const msgs = state.activeTab === "server" ? state.serverMessages : state.channelMessages;
        if (msgs.length === 0) {
            const empty = document.createElement("div");
            empty.className = "log-row";
            empty.textContent = state.connected
                ? t("chat.empty")
                : t("chat.connectPrompt");
            els.logList.appendChild(empty);
        }
        const search = state.chatSearch.trim().toLowerCase();
        const filteredMsgs = search
            ? msgs.filter((msg) => `${msg.senderNick} ${msg.text || ""}`.toLowerCase().includes(search))
            : msgs;
        if (filteredMsgs.length === 0) {
            const empty = document.createElement("div");
            empty.className = "log-row";
            empty.textContent = search ? t("chat.noSearchResults") : t("chat.empty");
            els.logList.appendChild(empty);
        }
        for (const msg of filteredMsgs) {
            const box = document.createElement("div");
            box.className = "chat-entry";
            box.dataset.messageId = String(msg.id);
            const meta = document.createElement("div");
            meta.className = "chat-meta";
            const time = document.createElement("span");
            time.className = "log-time";
            time.textContent = fmtTime(msg.timestampMs);
            const author = document.createElement("span");
            author.className = "chat-author";
            author.textContent = msg.senderNick;
            meta.append(time, author);
            box.appendChild(meta);

            if (msg.deleted) {
                const deleted = document.createElement("div");
                deleted.className = "chat-body chat-deleted";
                deleted.textContent = t("chat.deleted");
                box.appendChild(deleted);
            } else if (msg.text) {
                const body = document.createElement("div");
                body.className = "chat-body";
                body.innerHTML = linkifyChatText(msg.text);
                box.appendChild(body);
            }

            if (msg.imageDataUrl && isAllowedImageDataUrl(msg.imageDataUrl)) {
                const img = document.createElement("img");
                img.className = "chat-img";
                img.src = msg.imageDataUrl;
                img.alt = msg.imageName || t("chat.imageAlt");
                img.addEventListener("click", () => {
                    els.lightboxImg.src = msg.imageDataUrl;
                    els.lightbox.classList.remove("hidden");
                });
                box.appendChild(img);
            }

            els.logList.appendChild(box);
        }
    }

    if (wasAtBottom) {
        els.logScroll.scrollTop = els.logScroll.scrollHeight;
    }
}

async function processImageFile(file) {
    if (!file) return;
    const okTypes = ["image/png", "image/jpeg", "image/webp", "image/gif"];
    if (!okTypes.includes(file.type)) {
        pushLocalLog("err", t("log.imgOnlyAllowed"));
        return;
    }

    const readDataUrl = (blob) =>
        new Promise((resolve, reject) => {
            const r = new FileReader();
            r.onload = () => resolve(String(r.result || ""));
            r.onerror = reject;
            r.readAsDataURL(blob);
        });

    try {
        let dataUrl = await readDataUrl(file);
        if (file.type !== "image/gif" && (file.size > 350_000 || dataUrl.length > 500_000)) {
            const img = await new Promise((resolve, reject) => {
                const el = new Image();
                el.onload = () => resolve(el);
                el.onerror = reject;
                el.src = dataUrl;
            });
            const maxDim = 1280;
            const scale = Math.min(1, maxDim / Math.max(img.width, img.height));
            const canvas = document.createElement("canvas");
            canvas.width = Math.max(1, Math.round(img.width * scale));
            canvas.height = Math.max(1, Math.round(img.height * scale));
            canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
            dataUrl = canvas.toDataURL("image/jpeg", 0.82);
        }

        if (dataUrl.length > 2_350_000) {
            pushLocalLog("err", t("log.imgTooLarge"));
            return;
        }

        state.pendingImage = { dataUrl, name: file.name || "image.jpg" };
        els.pendingThumb.src = dataUrl;
        els.pendingName.textContent = state.pendingImage.name;
        els.pendingBar.classList.remove("hidden");
    } catch {
        pushLocalLog("err", t("log.imgReadErr"));
    }
}

function clearPendingImage() {
    state.pendingImage = null;
    els.fileInput.value = "";
    els.pendingBar.classList.add("hidden");
}

function requestSwitchRoom(ch) {
    if (!state.connected) return;
    if (ch.hasPassword && !state.isAdmin) {
        state.pendingPasswordRoom = ch.id;
        els.pwTitle.textContent = t("modal.pwTitle", { channel: ch.name });
        els.pwInput.value = "";
        els.pwModal.classList.remove("hidden");
        els.pwInput.focus();
        return;
    }
    invoke?.("switch_room", { roomId: ch.id, password: null }).catch((e) =>
        pushLocalLog("err", String(e))
    );
}

async function doConnect(overridePin = null, favoriteChannel = null) {
    if (!invoke) {
        pushLocalLog("err", t("log.runViaTauri"));
        return;
    }
    const server = els.serverInput.value.trim();
    const nick = els.nickInput.value.trim() || t("user.defaultNick");
    if (!server) return;
    clearTimeout(state.reconnectTimer);

    localStorage.setItem("va_server_v3", server);
    localStorage.setItem("va_nick_v3", nick);
    state.serverAddr = server;
    state.nick = nick;
    const favorite = findFavorite(server);
    state.pendingConnectChannel = favoriteChannel || (favorite ? {
        channelId: Number.isFinite(Number(favorite.channelId)) ? Number(favorite.channelId) : null,
        channelName: favorite.channelName || "",
        channelPassword: favorite.channelPassword || "",
    } : null);

    const pin = overridePin ?? (findFavorite(server)?.fingerprint || null);
    state.connecting = true;
    if (state.connectTimer) clearTimeout(state.connectTimer);
    state.connectTimer = setTimeout(() => {
        if (state.connecting && !state.connected) {
            state.connecting = false;
            pushLocalLog("err", t("log.connectTimeout"));
            renderTopbar();
        }
    }, 12000);

    renderTopbar();
    pushLocalLog("info", t("log.connecting", { server, nick }));
    try {
        await invoke("connect", {
            server,
            nick,
            pinnedFingerprint: pin || null,
            serverPassword: (els.serverPasswordInput?.value || "").trim() || null,
            initialRoomId: state.pendingConnectChannel?.channelId ?? null,
            initialRoomName: state.pendingConnectChannel?.channelName || null,
            initialRoomPassword: state.pendingConnectChannel?.channelPassword || null,
            muted: state.muted,
            deafened: state.deafened,
            audio: state.audio,
        });
    } catch (err) {
        state.connecting = false;
        pushLocalLog("err", String(err));
        renderTopbar();
    }
}

async function doDisconnect() {
    try {
        await invoke?.("disconnect");
    } catch (err) {
        pushLocalLog("err", String(err));
    }
}

/* ===== Zdarzenia UI ===== */
els.form.addEventListener("submit", (e) => {
    e.preventDefault();
    if (state.connected) doDisconnect();
    else doConnect();
});
els.favStarBtn.addEventListener("click", toggleCurrentFavorite);
els.favoritesBtn.addEventListener("click", () => {
    const bar = document.getElementById("favorites-bar");
    const open = bar.classList.toggle("hidden") === false;
    els.favoritesBtn.classList.toggle("active", open);
    els.favoritesBtn.setAttribute("aria-expanded", String(open));
});
els.serverInput.addEventListener("input", renderTopbar);
els.adminBtn.addEventListener("click", openAdminModal);
els.claimOwnerBtn.addEventListener("click", () => {
    els.adminTokenInput.value = "";
    els.adminModal.classList.remove("hidden");
    els.adminTokenInput.focus();
});
els.newGroupBtn.addEventListener("click", () => openGroupEditor());
document.querySelectorAll("[data-admin-tab]").forEach((tab) => {
    tab.addEventListener("click", () => {
        document.querySelectorAll("[data-admin-tab]").forEach((other) => {
            other.classList.toggle("active", other === tab);
            other.setAttribute("aria-selected", String(other === tab));
        });
        document.querySelectorAll("[data-admin-panel]").forEach((panel) => {
            panel.classList.toggle("hidden", panel.dataset.adminPanel !== tab.dataset.adminTab);
        });
    });
});
els.unbanForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const identityId = els.unbanIdentity.value.trim();
    if (!identityId) return;
    try {
        await invoke?.("unban_identity", { identityId });
        els.unbanIdentity.value = "";
    } catch (error) {
        pushLocalLog("err", String(error));
    }
});
els.serverSettingsForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const name = els.serverNameInput.value.trim();
    const maxClients = Math.max(1, Math.min(500, Number(els.serverSlotsInput.value) || 500));
    const screenShare = {
        enabled: !!els.screenShareEnabled?.checked,
        maxWidth: Math.max(640, Math.min(7680, Number(els.screenShareWidth?.value) || 1920)),
        maxHeight: Math.max(360, Math.min(4320, Number(els.screenShareHeight?.value) || 1080)),
        maxFps: Math.max(1, Math.min(60, Number(els.screenShareFps?.value) || 30)),
        maxBandwidthMbps: Math.max(1, Math.min(100, Number(els.screenShareBandwidth?.value) || 12)),
    };
    if (!name) return;
    try {
        await invoke?.("update_server_settings", { name, maxClients, screenShare });
        state.serverName = name;
        state.maxClients = maxClients;
        state.screenShare = screenShare;
        renderTopbar();
        renderDetails(true);
    } catch (error) {
        pushLocalLog("err", String(error));
    }
});
els.groupForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const name = els.groupNameInput.value.trim();
    if (!name) return;
    const permissions = [...els.groupPermissions.querySelectorAll("input:checked")].map((input) => input.value);
    try {
        await invoke?.("save_group", { group: { id: state.editingGroupId, name, permissions } });
        els.groupModal.classList.add("hidden");
        state.adminSignature = "";
    } catch (error) {
        pushLocalLog("err", String(error));
    }
});
els.channelGroupsForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const groupIds = [...els.channelGroupsList.querySelectorAll("input:checked")].map((input) => input.value);
    try {
        await invoke?.("set_channel_groups", { roomId: state.editingChannelGroupsId, groupIds });
        els.channelGroupsModal.classList.add("hidden");
        state.adminSignature = "";
    } catch (error) {
        pushLocalLog("err", String(error));
    }
});
els.adminPanelNewChannel.addEventListener("click", () => {
    els.adminPanelModal.classList.add("hidden");
    openChannelModal();
});
els.rotateAdminTokenBtn.addEventListener("click", async () => {
    if (!window.confirm(t("admin.confirmRotateToken"))) {
        return;
    }
    try {
        await invoke?.("rotate_admin_token");
    } catch (err) {
        pushLocalLog("err", String(err));
    }
});
els.checkServerUpdateBtn.addEventListener("click", async () => {
    if (state.serverUpdateAvailable) {
        if (!window.confirm(t("admin.confirmServerUpdate", { version: state.serverUpdateLatest }))) return;
        try {
            await invoke?.("apply_server_update");
        } catch (err) {
            pushLocalLog("err", String(err));
        }
    } else {
        els.serverUpdateStatus.textContent = t("admin.checkingUpdate");
        try {
            await invoke?.("check_server_update");
        } catch (err) {
            pushLocalLog("err", String(err));
        }
    }
});
els.muteBtn.addEventListener("click", toggleMute);
els.deafenBtn.addEventListener("click", toggleDeafen);
els.settingsBtn.addEventListener("click", openSettingsModal);
els.txModeChip.addEventListener("click", openSettingsModal);
els.newChannelBtn.addEventListener("click", openChannelModal);

// Zdarzenia okna Ustawień
els.refreshDevicesBtn.addEventListener("click", refreshAudioDevices);
els.setInputDevice.addEventListener("change", () => {
    state.audio.inputDevice = els.setInputDevice.value || null;
    saveAndSyncAudio();
});
els.setOutputDevice.addEventListener("change", () => {
    state.audio.outputDevice = els.setOutputDevice.value || null;
    saveAndSyncAudio();
});
els.setMicGain.addEventListener("input", () => {
    state.audio.micGain = Number(els.setMicGain.value) / 100;
    saveAndSyncAudio();
});
els.setMasterGain.addEventListener("input", () => {
    state.audio.masterGain = Number(els.setMasterGain.value) / 100;
    saveAndSyncAudio();
});
els.setAutoLeveling?.addEventListener("change", () => {
    state.audio.autoLeveling = Boolean(els.setAutoLeveling.checked);
    saveAndSyncAudio();
});
els.micTestBtn?.addEventListener("click", () => {
    setMicTest(!state.micTestEnabled);
});
els.setNsEnabled.addEventListener("change", () => {
    state.audio.noiseSuppression = els.setNsEnabled.checked;
    saveAndSyncAudio();
    renderDetails(true);
    renderBottom();
    if (!els.settingsModal.classList.contains("hidden")) syncSettingsUi();
});
els.setVadThreshold.addEventListener("input", () => {
    state.audio.vadThreshold = pctToLevel(Number(els.setVadThreshold.value));
    saveAndSyncAudio();
});
els.modeVadBtn.addEventListener("click", () => {
    state.audio.pttEnabled = false;
    stopPttCapture();
    saveAndSyncAudio();
    renderDetails(true);
    renderBottom();
    if (!els.settingsModal.classList.contains("hidden")) syncSettingsUi();
});
els.modePttBtn.addEventListener("click", () => {
    state.audio.pttEnabled = true;
    saveAndSyncAudio();
    renderDetails(true);
    renderBottom();
    if (!els.settingsModal.classList.contains("hidden")) syncSettingsUi();
});
els.setPttSelect.addEventListener("change", () => {
    state.audio.pttVkey = Number(els.setPttSelect.value) || 0x56;
    saveAndSyncAudio();
    renderDetails(true);
    renderBottom();
    if (!els.settingsModal.classList.contains("hidden")) syncSettingsUi();
});
els.recordPttBtn.addEventListener("click", startPttCapture);
els.setSfxEnabled.addEventListener("change", () => {
    state.audio.sfxEnabled = els.setSfxEnabled.checked;
    saveAndSyncAudio();
});
els.setSfxChannelOnly.addEventListener("change", () => {
    state.audio.sfxScopeChannelOnly = els.setSfxChannelOnly.checked;
    saveAndSyncAudio();
});
els.setAutoReconnect.addEventListener("change", () => {
    state.autoReconnect = els.setAutoReconnect.checked;
    localStorage.setItem("va_auto_reconnect_v1", String(state.autoReconnect));
});
els.setSfxVol.addEventListener("input", () => {
    state.audio.sfxVolume = Number(els.setSfxVol.value) / 100;
    saveAndSyncAudio();
});
els.resetAudioBtn.addEventListener("click", () => {
    stopPttCapture();
    state.audio = { ...DEFAULT_AUDIO };
    saveAndSyncAudio();
    refreshAudioDevices();
    renderDetails(true);
    renderBottom();
    if (!els.settingsModal.classList.contains("hidden")) syncSettingsUi();
});

els.adminForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const token = els.adminTokenInput.value.trim();
    if (!token) return;
    els.adminModal.classList.add("hidden");
    els.groupModal.classList.add("hidden");
    els.channelGroupsModal.classList.add("hidden");
    try {
        await invoke?.("claim_admin", { token });
    } catch (err) {
        pushLocalLog("err", String(err));
    }
});

els.kickForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!state.pendingModAction) return;
    const { mode, userId } = state.pendingModAction;
    state.pendingModAction = null;
    els.kickModal.classList.add("hidden");
    const reason = els.kickReasonInput.value.trim() || null;
    const cmd = mode === "ban" ? "ban_user" : "kick_user";
    try {
        await invoke?.(cmd, { targetUserId: userId, reason });
    } catch (err) {
        pushLocalLog("err", String(err));
    }
});

els.permLobby.addEventListener("change", () => {
    els.permCanSpeak.disabled = els.permLobby.checked;
    els.permLobbyPermissions.checked = els.permLobby.checked;
    if (els.permLobby.checked) {
        els.permCanSpeak.checked = false;
    } else {
        els.permCanSpeak.checked = true;
    }
});
els.permLobbyPermissions.addEventListener("change", () => {
    els.permLobby.checked = els.permLobbyPermissions.checked;
    els.permCanSpeak.disabled = els.permLobbyPermissions.checked;
    if (els.permLobbyPermissions.checked) {
        els.permCanSpeak.checked = false;
    } else {
        els.permCanSpeak.checked = true;
    }
});

els.channelForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const name = els.chName.value.trim();
    if (!name) return;
    const maxUsers = Math.max(0, Math.min(500, Number(els.chLimit.value) || 0));
    const permissions = {
        canJoin: els.permCanJoin.checked,
        canSpeak: !(state.pendingPermissionChannelId ? els.permLobbyPermissions.checked : els.permLobby.checked) && els.permCanSpeak.checked,
        canChat: els.permCanChat.checked,
        canMute: els.permCanMute.checked,
        canMove: els.permCanMove.checked,
        canManage: els.permCanManage.checked,
    };
    if (state.pendingChannelEditId) {
        const channel = state.channels.find((item) => item.id === state.pendingChannelEditId);
        if (channel?.hasPassword && !els.chPass.value.trim() &&
            !window.confirm(t("channel.confirmClearPassword"))) return;
        try {
            await invoke?.("update_channel", {
                roomId: state.pendingChannelEditId,
                name,
                desc: els.chDesc.value.trim(),
                password: els.chPass.value.trim() || null,
                maxUsers,
                minRole: els.chRole.value,
                parentId: els.chParent.value ? Number(els.chParent.value) : null,
            });
            await invoke?.("update_channel_permissions", {
                roomId: state.pendingChannelEditId,
                canJoin: channel?.permissions?.canJoin ?? true,
                canSpeak: !els.permLobby.checked,
                canChat: channel?.permissions?.canChat ?? true,
                canMute: channel?.permissions?.canMute ?? false,
                canMove: channel?.permissions?.canMove ?? false,
                canManage: channel?.permissions?.canManage ?? false,
            });
            state.pendingChannelEditId = null;
            els.channelModal.classList.add("hidden");
        } catch (err) {
            pushLocalLog("err", String(err));
        }
        return;
    }
    if (state.pendingPermissionChannelId) {
        try {
            await invoke?.("update_channel_permissions", {
                roomId: state.pendingPermissionChannelId,
                ...permissions,
            });
            state.pendingPermissionChannelId = null;
            els.channelModal.classList.add("hidden");
        } catch (err) {
            pushLocalLog("err", String(err));
        }
        return;
    }
    try {
        await invoke?.("create_channel", {
            name,
            desc: els.chDesc.value.trim(),
            password: els.chPass.value.trim() || null,
            maxUsers,
            minRole: els.chRole.value,
            parentId: els.chParent.value ? Number(els.chParent.value) : null,
            permissions,
        });
        els.channelModal.classList.add("hidden");
    } catch (err) {
        pushLocalLog("err", String(err));
    }
});

els.pwForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (state.pendingPasswordRoom == null) return;
    const roomId = state.pendingPasswordRoom;
    state.pendingPasswordRoom = null;
    els.pwModal.classList.add("hidden");
    try {
        await invoke?.("switch_room", {
            roomId,
            password: els.pwInput.value,
        });
    } catch (err) {
        pushLocalLog("err", String(err));
    }
});

document.querySelectorAll("[data-close]").forEach((btn) => {
    btn.addEventListener("click", () => {
        stopPttCapture();
        if (btn.dataset.close === "settings-modal" && state.micTestEnabled) setMicTest(false);
        document.getElementById(btn.dataset.close)?.classList.add("hidden");
    });
});

els.lightbox.addEventListener("click", () => els.lightbox.classList.add("hidden"));
document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !state.capturingPtt) {
        hideContextMenu();
        els.lightbox.classList.add("hidden");
        if (state.micTestEnabled) setMicTest(false);
        els.settingsModal.classList.add("hidden");
        els.adminModal.classList.add("hidden");
        els.kickModal.classList.add("hidden");
        els.channelModal.classList.add("hidden");
        els.pwModal.classList.add("hidden");
        els.profileModal.classList.add("hidden");
        els.socialModal.classList.add("hidden");
    }
});

els.tabEvents.addEventListener("click", () => { state.activeTab = "events"; renderTopbar(); renderBottom(); });
els.tabServer.addEventListener("click", () => { state.activeTab = "server"; renderTopbar(); renderBottom(); });
els.tabChannel.addEventListener("click", () => { state.activeTab = "channel"; renderTopbar(); renderBottom(); });
els.chatSearchInput.addEventListener("input", () => {
    state.chatSearch = els.chatSearchInput.value;
    renderBottom();
});
els.clearLogBtn.addEventListener("click", () => { state.logs = []; if (state.activeTab === "events") renderBottom(); });

els.attachBtn.addEventListener("click", () => els.fileInput.click());
els.fileInput.addEventListener("change", () => {
    if (els.fileInput.files?.[0]) processImageFile(els.fileInput.files[0]);
});
els.pendingRemove.addEventListener("click", clearPendingImage);

els.chatInput.addEventListener("paste", (e) => {
    const items = e.clipboardData?.items || [];
    for (const item of items) {
        if (item.type.startsWith("image/")) {
            const f = item.getAsFile();
            if (f) {
                e.preventDefault();
                processImageFile(f);
                break;
            }
        }
    }
});

els.dockPane.addEventListener("dragover", (e) => {
    e.preventDefault();
    els.dockPane.classList.add("drag-over");
});
els.dockPane.addEventListener("dragleave", () => els.dockPane.classList.remove("drag-over"));
els.dockPane.addEventListener("drop", (e) => {
    e.preventDefault();
    els.dockPane.classList.remove("drag-over");
    const file = e.dataTransfer?.files?.[0];
    if (file) processImageFile(file);
});

els.chatForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!state.connected) {
        pushLocalLog("err", t("log.connectToSend"));
        return;
    }
    const text = els.chatInput.value.trim();
    const img = state.pendingImage;
    if (!text && !img) return;
    const scope = state.activeTab === "server" ? "server" : "channel";
    if (state.activeTab === "events") {
        state.activeTab = "channel";
        renderTopbar();
    }
    try {
        await invoke?.("send_chat", {
            scope,
            text,
            imageDataUrl: img ? img.dataUrl : null,
            imageName: img ? img.name : null,
        });
        els.chatInput.value = "";
        clearPendingImage();
    } catch (err) {
        pushLocalLog("err", String(err));
    }
});

// Splittery
els.vSplitter.addEventListener("mousedown", (e) => {
    e.preventDefault();
    const onMove = (ev) => {
        els.treePane.style.width = `${Math.max(210, Math.min(window.innerWidth - 220, ev.clientX))}px`;
    };
    const onUp = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
});
els.hSplitter.addEventListener("mousedown", (e) => {
    e.preventDefault();
    const onMove = (ev) => {
        const h = window.innerHeight - ev.clientY - 24;
        els.dockPane.style.height = `${Math.max(135, Math.min(window.innerHeight - 230, h))}px`;
    };
    const onUp = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
});

let polling = false;
async function pollState() {
    if (!invoke || polling) return;
    polling = true;
    try {
        const snap = await invoke("get_state");
        const wasConnected = state.connected;
        const prevRoomId = state.roomId;
        const prevUsers = state.users;

        state.connected = snap.connected;
        if (snap.connected) {
            state.connecting = false;
            if (state.connectTimer) {
                clearTimeout(state.connectTimer);
                state.connectTimer = null;
            }
            state.serverAddr = snap.serverAddr;
            state.serverName = snap.serverName || "";
            state.serverInfo = snap.serverInfo || "";
            state.maxClients = Number(snap.maxClients || 0);
            if (snap.screenShare) state.screenShare = snap.screenShare;
            state.fingerprint = snap.fingerprint;
            state.userId = snap.userId;
            state.identityId = snap.identityId || "";
            state.nick = snap.nick;
            state.isAdmin = Boolean(snap.isAdmin);
            const self = snap.users.find((user) => user.userId === snap.userId);
            state.role = self?.role || "user";
            state.groups = snap.groups || [];
            state.userGroups = self?.groups || [];
            state.effectivePermissions = state.groups.length ? (self?.effectivePermissions || []) : null;
            state.roomId = snap.roomId;
            state.channels = snap.channels;
            state.users = snap.users.filter((user) => {
                if (user.userId === snap.userId) return true;
                const channel = state.channels.find((item) => item.id === user.roomId);
                return channel && canViewChannelMembers(channel);
            });
            const adminSignature = JSON.stringify([state.groups, state.users.map((user) => [user.userId, user.role, user.groups]), state.channels]);
            if (state.adminSignature !== adminSignature) {
                state.adminSignature = adminSignature;
                if (!els.adminPanelModal.classList.contains("hidden") &&
                    els.groupModal.classList.contains("hidden") && els.channelGroupsModal.classList.contains("hidden")) {
                    openAdminPanel();
                }
            }
            state.micLevel = snap.micLevel;
            state.micSpeaking = snap.micSpeaking;
            state.peerLevels = new Map(snap.peerLevels.map((p) => [p.senderId, p]));
            state.rttMs = Number(snap.rttMs || 0);
            state.packetLossPct = Number(snap.packetLossPct || 0);
            state.linkStats = snap.linkStats || null;
            state.serverStats = snap.serverStats || null;
            state.serverStatsSupported = Boolean(snap.serverStatsSupported);
            state.serverUpdateCurrent = snap.serverUpdateCurrent || "";
            state.serverUpdateLatest = snap.serverUpdateLatest || "";
            state.serverUpdateAvailable = Boolean(snap.serverUpdateAvailable);
            state.serverUpdateInstalled = Boolean(snap.serverUpdateInstalled);
            state.serverUpdateMessage = snap.serverUpdateMessage || "";
            if (els.serverUpdateStatus) {
                const oldServer = state.role === "owner" &&
                    state.serverUpdateMessage === "Only the server owner can manage updates.";
                els.serverUpdateStatus.textContent = oldServer
                    ? t("server.updateOldServer")
                    : localizeMessage(state.serverUpdateMessage) ||
                    (state.serverUpdateLatest
                        ? t("server.version", { current: state.serverUpdateCurrent, latest: state.serverUpdateLatest })
                        : "");
            }
            if (els.checkServerUpdateBtn) {
                els.checkServerUpdateBtn.textContent = state.serverUpdateAvailable
                    ? t("admin.installUpdate")
                    : t("admin.checkUpdate");
            }

            if (!wasConnected) {
                state.selected = { kind: "channel", id: snap.roomId };
                syncSettingsUi();
                state.pendingConnectChannel = null;
                if (state.reconnectRoomId) {
                    const roomId = state.reconnectRoomId;
                    state.reconnectRoomId = null;
                    setTimeout(() => invoke?.("switch_room", {
                        roomId,
                        password: null,
                    }), 100);
                }
            } else if (snap.roomId !== prevRoomId) {
                triggerSfx("join_self");
            } else {
                const scopeRoom = state.audio.sfxScopeChannelOnly ? snap.roomId : null;
                const inScope = (u) => u.userId !== snap.userId && (scopeRoom === null || u.roomId === scopeRoom);
                const prevIds = new Set(prevUsers.filter(inScope).map((u) => u.userId));
                const currIds = new Set(state.users.filter(inScope).map((u) => u.userId));
                let joined = false;
                let left = false;
                for (const id of currIds) if (!prevIds.has(id)) joined = true;
                for (const id of prevIds) if (!currIds.has(id)) left = true;
                if (joined) triggerSfx("peer_join");
                else if (left) triggerSfx("peer_leave");
            }
        } else if (wasConnected) {
            state.reconnectRoomId = state.roomId;
            state.isAdmin = false;
            state.role = "user";
            state.identityId = "";
            state.groups = [];
            state.userGroups = [];
            state.effectivePermissions = null;
            state.adminSignature = "";
            state.channels = [];
            state.users = [];
            state.peerLevels.clear();
            state.micLevel = 0;
            state.micSpeaking = false;
            state.selected = { kind: "server", id: 0 };
            hideContextMenu();
            syncSettingsUi();
            // Not after a kick, ban or manual disconnect.
            if (snap.connectionLost && state.autoReconnect && els.serverInput.value.trim()) {
                pushLocalLog("info", t("reconnect.notice"));
                state.reconnectTimer = setTimeout(() => {
                    state.reconnectTimer = null;
                    doConnect(findFavorite(state.serverAddr)?.fingerprint || null);
                }, 3000);
            }
        }

        for (const entry of snap.logs || []) {
            if (entry.seq > state.lastLogSeq) {
                state.lastLogSeq = entry.seq;
                if (entry.kind === "err") state.adminSignature = "";
                state.logs.push({ time: fmtTime(), kind: entry.kind, text: localizeMessage(entry.text) });
                if (state.logs.length > 200) state.logs.shift();
                if (state.activeTab === "events") renderBottom();
            }
        }

        if (snap.lastError !== state.lastError) {
            state.lastError = snap.lastError;
            if (snap.lastError) {
                state.connecting = false;
                triggerSfx("alert");
                els.errorChip.textContent = localizeMessage(snap.lastError);
                els.errorChip.title = els.errorChip.textContent;
                els.errorChip.classList.remove("hidden");
            } else {
                els.errorChip.classList.add("hidden");
            }
        }

        if (snap.chatVersion !== state.chatVersion) {
            const firstSync = state.chatVersion === 0;
            const sync = await invoke("get_messages");
            state.chatVersion = sync.chatVersion;
            state.serverMessages = sync.serverMessages;
            state.channelMessages = sync.channelMessages;

            const allMsgs = [...sync.serverMessages, ...sync.channelMessages];
            const newest = allMsgs.reduce((a, b) => (b.id > (a?.id || 0) ? b : a), null);
            if (newest && newest.id > state.lastChatMsgId) {
                if (!firstSync && state.connected && newest.senderId !== state.userId) {
                    triggerSfx("chat_msg");
                }
                state.lastChatMsgId = newest.id;
            }

            if (state.activeTab !== "events") renderBottom();
        }

        renderTopbar();
        renderTree();
        renderDetails();
    } catch (err) {
        pushLocalLog("err", String(err));
    } finally {
        polling = false;
    }
}

renderFavorites();
syncSettingsUi();
pushLocalLog("info", t("log.ready"));
renderTopbar();
renderTree(true);
renderDetails(true);
renderBottom();

if (invoke) {
    pollState();
    setInterval(pollState, 80);
    setInterval(() => pollMicLevel().catch(() => {}), 30);
}

(() => {
  const bind = () => {
    const el = document.getElementById("speechGuardRange");
    const val = document.getElementById("speechGuardVal");
    if (!el || !val || el.dataset.sgBound) return;
    el.dataset.sgBound = "1";
    const apply = (send) => {
      const pct = Math.max(0, Math.min(100, Number(el.value) || 0));
      val.textContent = pct + "%";
      if (typeof state !== "undefined" && state.audio) {
        state.audio.speechGuardStrength = pct / 100;
      }
      if (send && typeof invoke !== "undefined" && typeof state !== "undefined" && state.connected) {
        invoke("update_audio_settings", {
          settings: { ...state.audio, speechGuardStrength: pct / 100 }
        }).catch((e) => {
          if (typeof pushLocalLog === "function") pushLocalLog("err", String(e));
        });
      }
    };
    el.addEventListener("input", () => apply(false));
    el.addEventListener("change", () => apply(true));
    apply(false);
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", bind);
  } else {
    bind();
  }
  window.addEventListener("focus", bind);
})();

(() => {
  const bindSpeechGuard = () => {
    const el = document.getElementById("speechGuardRange");
    const val = document.getElementById("speechGuardVal");
    if (!el || !val || el.dataset.sgBound) return;
    el.dataset.sgBound = "1";
    const apply = (send) => {
      const pct = Math.max(0, Math.min(100, Number(el.value) || 0));
      val.textContent = pct + "%";
      if (typeof state !== "undefined" && state.audio) {
        state.audio.speechGuardStrength = pct / 100;
      }
      if (send && typeof invoke !== "undefined" && typeof state !== "undefined" && state.connected) {
        invoke("update_audio_settings", {
          settings: { ...state.audio, speechGuardStrength: pct / 100 }
        }).catch((e) => {
          if (typeof pushLocalLog === "function") pushLocalLog("err", String(e));
        });
      }
    };
    el.addEventListener("input", () => apply(false));
    el.addEventListener("change", () => apply(true));
    apply(false);
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", bindSpeechGuard);
  } else {
    bindSpeechGuard();
  }
  window.addEventListener("focus", bindSpeechGuard);
})();

// --- Soundboard (lokalne pliki audio, bez limitu długości) ---
(function initSoundboard() {
    const SB_KEY = "squadtalk.soundboard.v1";
    const btn = document.getElementById("soundboard-btn");
    const modal = document.getElementById("soundboard-modal");
    const closeBtn = document.getElementById("sb-close-btn");
    const volInput = document.getElementById("sb-volume");
    const volVal = document.getElementById("sb-volume-val");
    const monChk = document.getElementById("sb-monitor");
    const stopBtn = document.getElementById("sb-stop-btn");
    const nameInput = document.getElementById("sb-name-input");
    const pathInput = document.getElementById("sb-path-input");
    const pickBtn = document.getElementById("sb-pick-btn");
    const addBtn = document.getElementById("sb-add-btn");
    const listEl = document.getElementById("sb-list");
    if (!btn || !modal || !listEl) return;
    const callTauri = (cmd, args) => {
        if (typeof invoke === "function") return invoke(cmd, args);
        if (window.__TAURI__?.core?.invoke) return window.__TAURI__.core.invoke(cmd, args);
        return Promise.reject("Tauri API unavailable");
    };

    let sb = { volume: 80, monitor: true, clips: [] };
    let recordingIdx = null;
    const sbT = (k, fb) => {
        if (window.SquadI18n) {
            const v = window.SquadI18n.t(k);
            if (v && v !== k) return v;
        }
        return fb;
    };
    const fireSbPlay = (clip) => {
        const args = { path: clip.path, gain: Number(sb.volume) / 100, monitor: Boolean(sb.monitor) };
        if (typeof callTauri === "function") return callTauri("play_soundboard", args).catch(console.error);
        if (typeof invoke === "function") return invoke("play_soundboard", args).catch(console.error);
        if (window.__TAURI__?.core?.invoke) return window.__TAURI__.core.invoke("play_soundboard", args).catch(console.error);
    };
    function formatSbCombo(e) {
        if (["Control", "Shift", "Alt", "Meta", "OS"].includes(e.key)) return "";
        const code = e.code || "";
        let key = "";
        if (/^Key[A-Z]$/.test(code)) key = code.slice(3);
        else if (/^Digit[0-9]$/.test(code)) key = code.slice(5);
        else if (/^Numpad[0-9]$/.test(code)) key = "Num" + code.slice(6);
        else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) key = code;
        else if (code === "Space") key = "Space";
        else if (code === "Minus") key = "-";
        else if (code === "Equal") key = "=";
        else if (code === "BracketLeft") key = "[";
        else if (code === "BracketRight") key = "]";
        else if (code === "Semicolon") key = ";";
        else if (code === "Comma") key = ",";
        else if (code === "Period") key = ".";
        else if (code === "Slash") key = "/";
        else if (code === "Backslash") key = "\\";
        else if (code === "Backquote") key = "`";
        else if (code === "Quote") key = String.fromCharCode(39);
        else key = (e.key && e.key.length === 1) ? e.key.toUpperCase() : (code || e.key);
        if (!key) return "";
        const parts = [];
        if (e.ctrlKey) parts.push("Ctrl");
        if (e.altKey) parts.push("Alt");
        if (e.shiftKey) parts.push("Shift");
        if (e.metaKey) parts.push("Win");
        parts.push(key);
        return parts.join("+");
    }
    try {
        const raw = localStorage.getItem(SB_KEY);
        if (raw) sb = { ...sb, ...JSON.parse(raw) };
    } catch (_) {}

    function saveSb() {
        localStorage.setItem(SB_KEY, JSON.stringify(sb));
    }

    function renderSb() {
        if (volInput) volInput.value = String(sb.volume);
        if (volVal) volVal.textContent = sb.volume + "%";
        if (monChk) monChk.checked = Boolean(sb.monitor);
        listEl.innerHTML = "";
        if (!sb.clips.length) {
            const empty = document.createElement("div");
            empty.style.cssText = "grid-column:1/-1;font-size:12px;color:var(--text-dim);";
            empty.textContent = (window.SquadI18n ? window.SquadI18n.t("sb.empty") : "No clips yet.");
            listEl.appendChild(empty);
            return;
        }
        sb.clips.forEach((clip, idx) => {
            const wrap = document.createElement("div");
            wrap.style.cssText = "display:flex;gap:4px;align-items:center;";
            const play = document.createElement("button");
            play.type = "button";
            play.className = "btn btn-subtle";
            play.style.cssText = "flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;text-align:left;";
            play.title = clip.path;
            play.textContent = clip.name;
            play.addEventListener("click", () => {
                callTauri("play_soundboard", {
                    path: clip.path,
                    gain: Number(sb.volume) / 100,
                    monitor: Boolean(sb.monitor)
                }).catch(console.error);
            });
            const del = document.createElement("button");
            del.type = "button";
            del.className = "link-btn";
            del.title = (window.SquadI18n ? window.SquadI18n.t("sb.remove") : "Remove");
            del.textContent = "×";
            del.addEventListener("click", () => {
                recordingIdx = null;
                sb.clips.splice(idx, 1);
                saveSb();
                renderSb();
            });
            const bindBtn = document.createElement("button");
            bindBtn.type = "button";
            const isRec = recordingIdx === idx;
            bindBtn.className = isRec ? "btn btn-accent" : "btn btn-subtle";
            bindBtn.style.cssText = "flex-shrink:0;font-size:11px;padding:3px 6px;font-family:monospace;min-width:34px;";
            bindBtn.textContent = isRec ? "..." : (clip.hotkey || sbT("sb.hotkeyBtn", "Key"));
            bindBtn.title = isRec ? sbT("sb.hotkeyPress", "Press shortcut (Esc = cancel, Backspace = clear)") : sbT("sb.hotkeySet", "Assign keyboard shortcut");
            bindBtn.addEventListener("click", (e) => {
                e.stopPropagation();
                recordingIdx = (recordingIdx === idx) ? null : idx;
                renderSb();
            });
            wrap.append(play, bindBtn, del);
            listEl.appendChild(wrap);
        });
    }

    btn.addEventListener("click", () => { renderSb(); modal.classList.remove("hidden"); });
    closeBtn?.addEventListener("click", () => { recordingIdx = null; modal.classList.add("hidden"); });
    modal.addEventListener("click", (e) => { if (e.target === modal) { recordingIdx = null; modal.classList.add("hidden"); } });
    volInput?.addEventListener("input", () => {
        sb.volume = Number(volInput.value);
        if (volVal) volVal.textContent = sb.volume + "%";
        saveSb();
    });
    monChk?.addEventListener("change", () => { sb.monitor = monChk.checked; saveSb(); });
    stopBtn?.addEventListener("click", () => { callTauri("stop_soundboard").catch(console.error); });
    addBtn?.addEventListener("click", () => {
        const path = (pathInput?.value || "").trim().replace(/^"|"$/g, "");
        if (!path) return;
        const fallbackName = path.split(/[\\/]/).pop() || (window.SquadI18n ? window.SquadI18n.t("sb.defaultClip") : "Clip");
        const name = (nameInput?.value || "").trim() || fallbackName.replace(/\.(mp3|wav|ogg|flac|m4a|aac)$/i, "");
        sb.clips.push({ name, path });
        if (nameInput) nameInput.value = "";
        if (pathInput) pathInput.value = "";
        saveSb();
        renderSb();
    });
    window.addEventListener("keydown", (e) => {
        if (recordingIdx !== null) {
            e.preventDefault();
            e.stopPropagation();
            if (e.key === "Escape") {
                recordingIdx = null;
                renderSb();
                return;
            }
            if (!e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey && (e.key === "Backspace" || e.key === "Delete")) {
                if (sb.clips[recordingIdx]) {
                    sb.clips[recordingIdx].hotkey = "";
                    saveSb();
                }
                recordingIdx = null;
                renderSb();
                return;
            }
            const combo = formatSbCombo(e);
            if (!combo) return;
            sb.clips.forEach((c, i) => { if (i !== recordingIdx && c.hotkey === combo) c.hotkey = ""; });
            if (sb.clips[recordingIdx]) {
                sb.clips[recordingIdx].hotkey = combo;
                saveSb();
            }
            recordingIdx = null;
            renderSb();
            return;
        }
        if (e.repeat) return;
        const tag = (e.target && e.target.tagName) ? e.target.tagName.toUpperCase() : "";
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || (e.target && e.target.isContentEditable)) return;
        const combo = formatSbCombo(e);
        if (!combo) return;
        const hit = sb.clips.find((c) => c.hotkey && c.hotkey === combo);
        if (hit) {
            e.preventDefault();
            fireSbPlay(hit);
        }
    }, true);
    function addClipFromPath(rawPath) {
        const p = (rawPath || "").trim().replace(/^"|"$/g, "");
        if (!p || !/\.(mp3|wav|ogg|flac|m4a|aac)$/i.test(p)) return false;
        const fallbackName = p.split(/[\\/]/).pop() || (window.SquadI18n ? window.SquadI18n.t("sb.defaultClip") : "Clip");
        const name = (nameInput?.value || "").trim() || fallbackName.replace(/\.(mp3|wav|ogg|flac|m4a|aac)$/i, "");
        sb.clips.push({ name, path: p });
        if (nameInput) nameInput.value = "";
        if (pathInput) pathInput.value = "";
        saveSb();
        renderSb();
        return true;
    }
    pickBtn?.addEventListener("click", async () => {
        try {
            const selected = await (typeof callTauri === "function" ? callTauri("pick_wav_file") : invoke("pick_wav_file"));
            if (selected) {
                if (pathInput) pathInput.value = selected;
                if (!nameInput?.value?.trim()) {
                    addClipFromPath(selected);
                }
            }
        } catch (err) { console.error(err); }
    });
    try {
        const curWin = window.__TAURI__?.webview?.getCurrentWebview?.();
        if (curWin && typeof curWin.onDragDropEvent === "function") {
            curWin.onDragDropEvent((ev) => {
                if (modal.classList.contains("hidden")) return;
                const payload = ev?.payload;
                if (!payload || payload.type !== "drop") return;
                (payload.paths || []).forEach((p) => addClipFromPath(p));
            });
        }
    } catch (_) {}
    window.addEventListener("squad:lang-changed", renderSb);
})();

// --- Tryb P2P (E2EE) — Invite Code + wskaznik ---
(function initP2pUi() {
    const RELAY_KEY = "squadtalk.relay.addr.v1";
    const btn = document.getElementById("p2p-btn");
    let p2pPollTimer = null;
    function startP2pStatusPoll() {
        if (p2pPollTimer) return;
        p2pPollTimer = setInterval(async () => {
            try {
                const st = await callTauri("p2p_status");
                if (!st || !st.active) {
                    clearInterval(p2pPollTimer);
                    p2pPollTimer = null;
                    return;
                }
                const label = st.transport === "direct"
                    ? t("p2p.statusDirect", { target: st.peer_addr || st.room_code })
                    : st.transport === "relay"
                        ? t("p2p.statusRelay", { code: st.room_code })
                        : t("p2p.statusPunching", { code: st.room_code });
                if (statusEl) statusEl.textContent = label;
                if (badge) badge.classList.remove("hidden");
            } catch (_) {}
        }, 1000);
    }
    const badge = document.getElementById("e2ee-badge");
    const modal = document.getElementById("p2p-modal");
    const closeBtn = document.getElementById("p2p-close-btn");
    const relayInput = document.getElementById("p2p-relay-addr");
    const roomInput = document.getElementById("p2p-room-name");
    const passChk = document.getElementById("p2p-has-pass");
    const createBtn = document.getElementById("p2p-create-btn");
    const copyBtn = document.getElementById("p2p-copy-btn");
    const outInput = document.getElementById("p2p-invite-out");
    const inInput = document.getElementById("p2p-invite-in");
    const decodeBtn = document.getElementById("p2p-decode-btn");
    const statusEl = document.getElementById("p2p-status");
    if (!btn || !modal) return;

    if (relayInput) {
        relayInput.value = localStorage.getItem(RELAY_KEY) || "";
        relayInput.addEventListener("change", () => localStorage.setItem(RELAY_KEY, relayInput.value.trim()));
    }

    const callTauri = (cmd, args) => {
        if (typeof invoke === "function") return invoke(cmd, args);
        if (window.__TAURI__?.core?.invoke) return window.__TAURI__.core.invoke(cmd, args);
        return Promise.reject("Tauri API unavailable");
    };

    btn.addEventListener("click", () => modal.classList.remove("hidden"));
    closeBtn?.addEventListener("click", () => modal.classList.add("hidden"));
    modal.addEventListener("click", (e) => { if (e.target === modal) modal.classList.add("hidden"); });

    createBtn?.addEventListener("click", async () => {
        const relayAddr = (relayInput?.value || "").trim();
        const roomName = (roomInput?.value || "").trim();
        const hasPassword = Boolean(passChk?.checked);
        if (relayAddr) localStorage.setItem(RELAY_KEY, relayAddr);
        try {
            const code = await callTauri("p2p_start_host", { relayAddr, roomName, hasPassword, nick: (document.getElementById("nick-input")?.value || "").trim() });
            if (outInput) outInput.value = code;
            if (copyBtn) copyBtn.disabled = false;
            if (badge) badge.classList.remove("hidden");
            if (statusEl) statusEl.textContent = t("p2p.roomRegistered", { code });
            startP2pStatusPoll();
        } catch (err) {
            if (statusEl) statusEl.textContent = t("p2p.errPrefix", { err });
        }
    });

    copyBtn?.addEventListener("click", async () => {
        if (!outInput?.value) return;
        await navigator.clipboard.writeText(outInput.value).catch(() => {});
        if (statusEl) statusEl.textContent = t("p2p.copied");
    });

    decodeBtn?.addEventListener("click", async () => {
        const code = (inInput?.value || "").trim();
        const relayAddr = (relayInput?.value || "").trim();
        if (!code) return;
        try {
            if (!code.startsWith("ST-P2P-")) {
                const info = await callTauri("p2p_join_room", { relayAddr, roomCode: code, nick: (document.getElementById("nick-input")?.value || "").trim() });
                if (badge) badge.classList.remove("hidden");
                if (statusEl) statusEl.textContent = t("p2p.connecting", { info });
                startP2pStatusPoll();
            } else {
                const inv = await callTauri("decode_p2p_invite", { code });
                if (badge) badge.classList.remove("hidden");
                if (statusEl) statusEl.textContent = t("p2p.codeValid", { room: inv.room_name, addr: inv.host_addr });
            }
        } catch (err) {
            if (statusEl) statusEl.textContent = t("p2p.errPrefix", { err });
        }
    });
})();
window.addEventListener("squad:lang-changed", () => { window.SquadI18n?.applyI18nDom?.(); });

// === SquadTalk auto-update (Tauri invoke) ===
async function checkSquadTalkUpdate() {
  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  if (!invoke) {
    throw new Error(t("update.noTauri"));
  }
  const info = await invoke("check_update");
  console.log("Update info:", info);
  return info;
}

async function applySquadTalkUpdate() {
  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  if (!invoke) {
    throw new Error(t("update.noTauri"));
  }
  return await invoke("apply_update");
}

// === SquadTalk auto-update UI binding (i18n EN/PL) ===
function tUpdate(key, fallback, vars = {}) {
  if (window.SquadI18n?.t) {
    const translated = window.SquadI18n.t(key, vars);
    if (typeof translated === "string" && translated !== key) {
      return translated;
    }
  }
  return Object.entries(vars).reduce((s, [k, v]) => s.replaceAll(`{${k}}`, String(v)), fallback);
}

function setUpdateStatus(text, isError = false) {
  const el = document.querySelector("#update-status, [data-update-status]");
  if (el) {
    el.textContent = text;
    el.dataset.error = isError ? "1" : "0";
  }
  console[isError ? "error" : "log"]("[update]", text);
}

function isReleaseNotFoundError(err) {
  const msg = String(err?.message ?? err ?? "");
  return msg.includes("404") || /not found/i.test(msg);
}

async function onCheckUpdateClick(btn) {
  if (btn) btn.disabled = true;
  setUpdateStatus(tUpdate("update.checking", "Checking for updates…"));
  try {
    const info = await checkSquadTalkUpdate();
    const applyBtn = document.querySelector("#apply-update-btn, [data-action='apply-update']");
    if (info && (info.has_update ?? info.available)) {
      const ver = info.latest_tag ?? info.latest_version ?? info.version ?? tUpdate("update.newVersion", "new version");
      setUpdateStatus(tUpdate("update.available", "Update available: {version}", { version: ver }));
      if (applyBtn) applyBtn.disabled = false;
    } else {
      setUpdateStatus(tUpdate("update.upToDate", "SquadTalk is up to date."));
    }
  } catch (err) {
    if (isReleaseNotFoundError(err)) {
      setUpdateStatus(
        tUpdate("update.notFound", "No published release found (404)."),
        true
      );
    } else {
      const msg = err?.message ?? String(err);
      setUpdateStatus(tUpdate("update.checkFailed", "Could not check for updates: {error}", { error: msg }), true);
    }
  } finally {
    if (btn) btn.disabled = false;
  }
}

async function onApplyUpdateClick(btn) {
  if (btn) btn.disabled = true;
  setUpdateStatus(tUpdate("update.applying", "Downloading and installing update…"));
  try {
    await applySquadTalkUpdate();
    setUpdateStatus(tUpdate("update.started", "Update started. SquadTalk will restart to finish installing."));
  } catch (err) {
    if (isReleaseNotFoundError(err)) {
      setUpdateStatus(tUpdate("update.downloadNotFound", "Could not download the release package (404)."), true);
    } else {
      const msg = err?.message ?? String(err);
      setUpdateStatus(tUpdate("update.applyFailed", "Update failed: {error}", { error: msg }), true);
    }
    if (btn) btn.disabled = false;
  }
}

document.addEventListener("click", (ev) => {
  const checkBtn = ev.target.closest("#check-update-btn, [data-action='check-update']");
  if (checkBtn) {
    ev.preventDefault();
    onCheckUpdateClick(checkBtn);
    return;
  }
  const applyBtn = ev.target.closest("#apply-update-btn, [data-action='apply-update']");
  if (applyBtn) {
    ev.preventDefault();
    onApplyUpdateClick(applyBtn);
  }
});
// === BUY COFFEE EXTERNAL OPEN ===
document.addEventListener("click", async (e) => {
  const link = e.target.closest("#buy-coffee-btn, [data-external-url]");
  if (!link) return;
  e.preventDefault();
  const url = link.getAttribute("href") || link.dataset.externalUrl;
  if (!url || !/^https?:\/\//i.test(url)) return;

  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  if (typeof invoke === "function") {
    try {
      await invoke("open_external_url", { url });
      return;
    } catch (err) {
      console.warn("[buy-coffee] invoke open_external_url failed:", err);
    }
  }
  window.open(url, "_blank", "noopener,noreferrer");
});

// === Przycisk Rozłącz bezpośrednio w modalu P2P ===
(function initP2pModalLeaveBtn() {
    const callTauri = (cmd, args) => {
        if (typeof invoke === "function") return invoke(cmd, args);
        if (window.__TAURI__?.core?.invoke) return window.__TAURI__.core.invoke(cmd, args);
        return Promise.reject("Tauri API unavailable");
    };

    function attach() {
        const statusEl = document.getElementById("p2p-status");
        if (!statusEl || document.getElementById("p2p-modal-leave-btn")) return;

        const btn = document.createElement("button");
        btn.id = "p2p-modal-leave-btn";
        btn.type = "button";
        btn.setAttribute("data-i18n", "p2p.leaveBtn");
        btn.textContent = t("p2p.leaveBtn");
        btn.style.cssText = "display:none;margin-top:8px;width:100%;padding:7px 10px;border:none;border-radius:7px;background:#dc2626;color:#fff;font-weight:600;cursor:pointer;";

        btn.addEventListener("click", async () => {
            try {
                await callTauri("p2p_leave");
            } catch (err) {
                statusEl.textContent = t("p2p.errPrefix", { err });
                return;
            }
            btn.style.display = "none";
            const panel = document.getElementById("p2p-active-room-panel");
            if (panel) panel.style.display = "none";
            const badge = document.getElementById("e2ee-badge");
            if (badge) badge.classList.add("hidden");
            statusEl.textContent = t("status.disconnected");
        });

        window.addEventListener("squad:lang-changed", () => {
            btn.textContent = t("p2p.leaveBtn");
        });

        statusEl.insertAdjacentElement("afterend", btn);

        setInterval(async () => {
            try {
                const st = await callTauri("p2p_status");
                btn.style.display = (st && st.active) ? "block" : "none";
            } catch (_) {}
        }, 1000);
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", attach);
    } else {
        attach();
    }
})();


// === P2P Sidebar Channel (lewy panel zamiast Offline) ===
(function initP2pSidebarChannel() {
    const callTauri = (cmd, args) => {
        if (typeof invoke === "function") return invoke(cmd, args);
        if (window.__TAURI__?.core?.invoke) return window.__TAURI__.core.invoke(cmd, args);
        return Promise.reject("Tauri API unavailable");
    };

    function ensureSidebarBox() {
        let box = document.getElementById("p2p-sidebar-channel");
        if (box) return box;

        const pill = document.getElementById("tree-status-pill");
        const header = pill ? (pill.closest(".pane-header") || pill.parentElement?.parentElement || pill.parentElement) : null;
        if (!header || !header.parentElement) return null;

        box = document.createElement("div");
        box.id = "p2p-sidebar-channel";
        box.style.cssText = "display:none;margin:8px;padding:10px;border-radius:8px;background:rgba(30,41,59,0.75);border:1px solid #334155;font-size:12px;color:#e2e8f0;";
        box.innerHTML = [
            '<div style="display:flex;justify-content:space-between;align-items:center;gap:6px;margin-bottom:4px;">',
            '  <strong id="p2p-sb-title" data-i18n="p2p.sidebarTitle"></strong>',
            '  <span id="p2p-sb-sas" style="font-size:10px;color:#86efac;"></span>',
            '</div>',
            '<div id="p2p-sb-users" style="margin:6px 0;padding-left:10px;line-height:1.6;color:#cbd5e1;"></div>',
            '<button id="p2p-sb-leave" type="button" data-i18n="topbar.disconnect" style="width:100%;padding:5px 8px;border:none;border-radius:6px;background:#dc2626;color:#fff;font-size:11px;font-weight:600;cursor:pointer;"></button>'
        ].join("");

        header.insertAdjacentElement("afterend", box);
        const sbTitleEl = document.getElementById("p2p-sb-title");
        if (sbTitleEl) sbTitleEl.textContent = t("p2p.sidebarTitle");
        const sbLeaveBtn = document.getElementById("p2p-sb-leave");
        if (sbLeaveBtn) sbLeaveBtn.textContent = t("topbar.disconnect");

        sbLeaveBtn?.addEventListener("click", async () => {
            try {
                await callTauri("p2p_leave");
            } catch (err) {
                pushLocalLog("err", String(err));
                return;
            }
            box.style.display = "none";
            const pillEl = document.getElementById("tree-status-pill");
            if (pillEl) {
                pillEl.textContent = t("tree.offline");
                pillEl.className = "pill pill-off";
            }
            const panel = document.getElementById("p2p-active-room-panel");
            if (panel) panel.style.display = "none";
            const badge = document.getElementById("e2ee-badge");
            if (badge) badge.classList.add("hidden");
        });

        return box;
    }

    async function refreshSidebar() {
        try {
            const st = await callTauri("p2p_status");
            const box = ensureSidebarBox();
            const pill = document.getElementById("tree-status-pill");
            if (!box) return;

            const sbLeaveBtn = document.getElementById("p2p-sb-leave");
            if (sbLeaveBtn) sbLeaveBtn.textContent = t("topbar.disconnect");

            if (!st || !st.active) {
                box.style.display = "none";
                if (pill && pill.dataset.p2pActive === "1") {
                    pill.dataset.p2pActive = "0";
                    delete pill.dataset.p2pText;
                    delete pill.dataset.p2pClass;
                    pill.textContent = t("tree.offline");
                    pill.className = "pill pill-off";
                }
                return;
            }

            box.style.display = "block";
            if (pill) {
                pill.dataset.p2pActive = "1";
                if (st.transport === "direct") {
                    const txt = t("p2p.pillDirect");
                    pill.dataset.p2pText = txt;
                    pill.dataset.p2pClass = "pill pill-on";
                    pill.textContent = txt;
                    pill.className = "pill pill-on";
                } else if (st.transport === "relay") {
                    const txt = t("p2p.pillRelay");
                    pill.dataset.p2pText = txt;
                    pill.dataset.p2pClass = "pill pill-on";
                    pill.textContent = txt;
                    pill.className = "pill pill-on";
                } else {
                    const txt = t("p2p.pillPunching");
                    pill.dataset.p2pText = txt;
                    pill.dataset.p2pClass = "pill pill-off";
                    pill.textContent = txt;
                    pill.className = "pill pill-off";
                }
            }

            const titleEl = document.getElementById("p2p-sb-title");
            const sasEl = document.getElementById("p2p-sb-sas");
            const usersEl = document.getElementById("p2p-sb-users");

            if (titleEl) {
                titleEl.textContent = st.room_code ? `# ${st.room_code}` : t("p2p.sidebarTitle");
            }
            if (sasEl) {
                sasEl.textContent = st.sas_code ? ("E2EE " + st.sas_code) : "E2EE …";
            }
            if (usersEl) {
                usersEl.innerHTML = "";
                const youText = t("user.you");
                const myNick = (document.getElementById("nick-input")?.value || youText).trim() || youText;
                const selfRow = document.createElement("div");
                selfRow.textContent = `● ${myNick} (${youText})`;
                usersEl.appendChild(selfRow);

                if (st.peer_addr) {
                    const peerName = st.peer_nick || t("details.kindUser");
                    const modeText = st.transport === "relay" ? t("p2p.viaRelay") : t("p2p.viaDirect");
                    const peerRow = document.createElement("div");
                    peerRow.textContent = `● ${peerName} (${modeText})`;
                    usersEl.appendChild(peerRow);
                } else {
                    const waitRow = document.createElement("div");
                    waitRow.style.color = "#94a3b8";
                    waitRow.textContent = t("p2p.waitingPeer");
                    usersEl.appendChild(waitRow);
                }
            }
        } catch (_) {}
    }

    window.addEventListener("squad:lang-changed", refreshSidebar);

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", () => {
            refreshSidebar();
            setInterval(refreshSidebar, 1000);
        });
    } else {
        refreshSidebar();
        setInterval(refreshSidebar, 1000);
    }
})();


// === p2p-pill-lock-observer: zapobiega miganiu Offline <-> P2P ===
(function initP2pPillLock() {
    function install() {
        const pill = document.getElementById("tree-status-pill");
        if (!pill) return;

        const obs = new MutationObserver(() => {
            if (pill.dataset.p2pActive === "1" && pill.dataset.p2pText) {
                if (pill.textContent !== pill.dataset.p2pText) {
                    pill.textContent = pill.dataset.p2pText;
                }
                if (pill.dataset.p2pClass && pill.className !== pill.dataset.p2pClass) {
                    pill.className = pill.dataset.p2pClass;
                }
            }
        });
        obs.observe(pill, { childList: true, characterData: true, subtree: true, attributes: true, attributeFilter: ["class"] });
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", install);
    } else {
        install();
    }
})();


// === p2p-hide-offline-row: ukrywa wiersz Offline pod kartą P2P ===
(function initP2pHideOfflineRow() {
    function sync() {
        const box = document.getElementById("p2p-sidebar-channel");
        if (!box || !box.parentElement) return;
        const p2pActive = box.style.display !== "none";
        const offlineText = t("tree.offline");
        const siblings = box.parentElement.children;
        for (const el of siblings) {
            if (el === box) continue;
            if (el.id === "p2p-sidebar-channel") continue;
            const txt = (el.textContent || "").trim();
            if (txt === offlineText || txt === "Offline") {
                el.style.display = p2pActive ? "none" : "";
            }
        }
    }
    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", () => {
            sync();
            setInterval(sync, 500);
        });
    } else {
        sync();
        setInterval(sync, 500);
    }
})();

// === Auto-check update on startup (custom modal) ===
function showUpdateModal(latestTag, currentVersion) {
  if (document.getElementById("st-update-modal")) return;

  const overlay = document.createElement("div");
  overlay.id = "st-update-modal";
  overlay.className = "st-update-overlay";

  const curText = currentVersion ? `v${String(currentVersion).replace(/^v/, "")}` : "—";
  const verText = latestTag || t("update.newVersion");

  const dialog = document.createElement("div");
  dialog.className = "st-update-dialog";
  dialog.setAttribute("role", "dialog");
  dialog.setAttribute("aria-modal", "true");
  dialog.setAttribute("aria-labelledby", "st-update-title");

  const header = document.createElement("div");
  header.className = "st-update-header";
  const badgeEl = document.createElement("span");
  badgeEl.className = "st-update-badge";
  badgeEl.textContent = t("update.modalBadge");
  const titleEl = document.createElement("h3");
  titleEl.id = "st-update-title";
  titleEl.textContent = `SquadTalk ${verText}`;
  header.append(badgeEl, titleEl);

  const promptEl = document.createElement("p");
  promptEl.className = "st-update-text";
  promptEl.textContent = t("update.modalPrompt", { latest: verText, current: curText });

  const statusEl = document.createElement("p");
  statusEl.className = "st-update-status";
  statusEl.id = "st-update-status";

  const actions = document.createElement("div");
  actions.className = "st-update-actions";
  const laterBtn = document.createElement("button");
  laterBtn.type = "button";
  laterBtn.className = "st-btn st-btn-secondary";
  laterBtn.id = "st-update-later";
  laterBtn.textContent = t("update.laterBtn");

  const nowBtn = document.createElement("button");
  nowBtn.type = "button";
  nowBtn.className = "st-btn st-btn-primary";
  nowBtn.id = "st-update-now";
  nowBtn.textContent = t("update.nowBtn");

  actions.append(laterBtn, nowBtn);
  dialog.append(header, promptEl, statusEl, actions);
  overlay.appendChild(dialog);
  document.body.appendChild(overlay);

  const close = () => {
    document.removeEventListener("keydown", onKeyDown);
    overlay.remove();
  };
  const onKeyDown = (e) => {
    if (e.key === "Escape") close();
  };

  document.addEventListener("keydown", onKeyDown);
  overlay.addEventListener("click", (e) => {
    if (e.target === overlay) close();
  });

  laterBtn.addEventListener("click", close);
  nowBtn.addEventListener("click", async () => {
    nowBtn.disabled = true;
    laterBtn.disabled = true;
    nowBtn.textContent = t("update.updatingBtn");
    statusEl.textContent = t("update.verifying");
    try {
      await applySquadTalkUpdate();
    } catch (err) {
      statusEl.textContent = t("update.applyFailed", { error: String(err) });
      nowBtn.disabled = false;
      laterBtn.disabled = false;
      nowBtn.textContent = t("update.retryBtn");
    }
  });
}


function showUpdateBanner(info) {
  if (!info || !(info.has_update ?? info.available)) return;
  if (document.getElementById("st-update-banner")) return;

  const ver = info.latest_tag ?? info.latest_version ?? info.version ?? t("update.newVersion");
  const rawCur = info.current_version ?? "";
  const cur = rawCur ? `v${String(rawCur).replace(/^v/, "")}` : "";
  const bar = document.createElement("div");
  bar.id = "st-update-banner";
  bar.style.cssText = "position:fixed;left:16px;bottom:16px;z-index:9999;display:flex;align-items:center;gap:10px;background:#0f172a;color:#f8fafc;border:1px solid #38bdf8;padding:10px 14px;border-radius:8px;box-shadow:0 8px 24px rgba(0,0,0,0.4);font-size:13px;";

  const txt = document.createElement("span");
  const btn = document.createElement("button");
  btn.type = "button";
  btn.style.cssText = "background:#0284c7;color:#fff;border:0;padding:5px 10px;border-radius:6px;cursor:pointer;font-weight:600;";

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.textContent = "×";
  closeBtn.style.cssText = "background:transparent;color:#94a3b8;border:0;font-size:16px;cursor:pointer;padding:0 4px;";

  const syncBannerText = () => {
    txt.textContent = cur
      ? t("update.bannerText", { latest: ver, current: cur })
      : t("update.bannerTextNoCur", { latest: ver });
    btn.textContent = t("update.bannerBtn");
    closeBtn.title = t("btn.close");
    closeBtn.setAttribute("aria-label", t("btn.close"));
  };
  syncBannerText();

  const cleanup = () => {
    window.removeEventListener("squad:lang-changed", syncBannerText);
    bar.remove();
  };

  window.addEventListener("squad:lang-changed", syncBannerText);
  btn.onclick = () => {
    cleanup();
    showUpdateModal(ver, rawCur);
  };
  closeBtn.onclick = cleanup;

  bar.append(txt, btn, closeBtn);
  document.body.appendChild(bar);
}

async function autoCheckUpdateOnStartup() {
  try {
    const info = await checkSquadTalkUpdate();
    if (info && (info.has_update ?? info.available)) {
      showUpdateBanner(info);
    }
  } catch (err) {
    console.warn("[auto-update] Startup check failed:", err);
  }
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", () => setTimeout(autoCheckUpdateOnStartup, 2000));
} else {
  setTimeout(autoCheckUpdateOnStartup, 2000);
}

// === SquadTalk Poke notifications ===
(function initSquadTalkPoke() {
  const getInvoke = () => window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  const getListen = () => window.__TAURI__?.event?.listen;

  function showPokeToast(fromNick, message) {
    let container = document.getElementById("st-poke-toast-container");
    if (!container) {
      container = document.createElement("div");
      container.id = "st-poke-toast-container";
      container.style.cssText = "position:fixed;top:18px;right:18px;z-index:10050;display:flex;flex-direction:column;gap:8px;pointer-events:none;";
      document.body.appendChild(container);
    }
    const toast = document.createElement("div");
    toast.style.cssText = "background:#1e293b;color:#f8fafc;border:1px solid #f59e0b;border-left:4px solid #f59e0b;padding:12px 16px;border-radius:8px;box-shadow:0 10px 25px rgba(0,0,0,0.45);min-width:240px;max-width:340px;font-family:inherit;pointer-events:auto;";
    const title = document.createElement("div");
    title.style.cssText = "font-weight:700;font-size:13px;color:#fbbf24;margin-bottom:4px;";
    title.textContent = fromNick || t("poke.errorTitle");
    const body = document.createElement("div");
    body.style.cssText = "font-size:13px;opacity:0.95;word-break:break-word;";
    body.textContent = message || t("poke.defaultMsg");
    toast.appendChild(title);
    toast.appendChild(body);
    toast.onclick = () => toast.remove();
    container.appendChild(toast);
    setTimeout(() => { if (toast.parentNode) toast.remove(); }, 6000);
  }

  window.pokeUser = async function pokeUser(targetUserId, nick) {
    const invoke = getInvoke();
    if (!invoke) return;
    const targetName = nick || t("poke.fallbackUser", { id: targetUserId });
    const msg = window.prompt(t("poke.prompt", { nick: targetName }), t("poke.defaultPromptMsg"));
    if (msg === null) return;
    const trimmed = msg.trim();
    try {
      await invoke("poke_user", { targetUserId: Number(targetUserId), message: trimmed });
      appendPokeEventToUi(
        trimmed
          ? t("poke.eventOutMsg", { nick: targetName, msg: trimmed })
          : t("poke.eventOut", { nick: targetName }),
        "out"
      );
    } catch (err) {
      console.error("[poke] send failed:", err);
      appendPokeEventToUi(t("poke.eventErr", { nick: targetName, err: String(err) }), "err");
      showPokeToast(t("poke.errorTitle"), String(err));
    }
  };

  function bindListener() {
    const listen = getListen();
    if (!listen) {
      setTimeout(bindListener, 500);
      return;
    }
    listen("squadtalk://poked", (event) => {
      const p = event?.payload || {};
      const invoke = getInvoke();
      if (invoke) {
        invoke("play_sfx", { kind: "poke" }).catch((e) => console.warn("[poke] sfx err:", e));
      }
      showPokeModal(p);
    }).catch((e) => console.error("[poke] listen err:", e));
  }

  bindListener();
})();

function appendPokeEventToUi(text, kind = "poke") {
  const timeStr = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const tone = kind === "err" ? "error" : kind === "out" ? "info" : "ok";

  if (typeof state !== "undefined" && Array.isArray(state.logs)) {
    state.lastLogSeq = (Number(state.lastLogSeq) || 0) + 1;
    state.logs.push({
      seq: state.lastLogSeq,
      time: timeStr,
      text,
      kind: tone,
      scope: "events",
    });
    if (state.logs.length > 500) state.logs.shift();
    if (state.activeTab === "events" && typeof renderBottom === "function") {
      renderBottom();
    }
    return;
  }

  console.log(`[poke-event ${timeStr}]`, text);
}
function showPokeModal(payload) {
  const existing = document.getElementById("st-poke-modal");
  if (existing) existing.remove();

  const fromId = payload?.from_user_id ?? payload?.fromUserId;
  const fromNick = payload?.from_nick || payload?.fromNick || t("poke.fallbackUser", { id: fromId ?? "?" });
  const msg = (payload?.message || "").trim();

  appendPokeEventToUi(
    msg ? t("poke.eventInMsg", { nick: fromNick, msg }) : t("poke.eventIn", { nick: fromNick }),
    "poke"
  );

  const resolveInvoke = () => {
    return window.__TAURI__?.core?.invoke || window.__TAURI__?.invoke || window.__TAURI_INTERNALS__?.invoke || null;
  };

  const backdrop = document.createElement("div");
  backdrop.id = "st-poke-modal";
  backdrop.style.cssText =
    "position:fixed;inset:0;z-index:10000;display:flex;align-items:center;justify-content:center;background:rgba(2,6,23,0.65);backdrop-filter:blur(2px);";

  const card = document.createElement("div");
  card.style.cssText =
    "min-width:320px;max-width:460px;width:90%;background:#0f172a;color:#f8fafc;border:1px solid #38bdf8;border-radius:12px;padding:20px;box-shadow:0 20px 50px rgba(0,0,0,0.6);display:flex;flex-direction:column;gap:12px;";

  const title = document.createElement("div");
  title.textContent = t("poke.modalTitle", { nick: fromNick });
  title.style.cssText = "font-size:18px;font-weight:700;color:#e0f2fe;";

  const body = document.createElement("div");
  body.textContent = msg || t("poke.modalDefaultBody");
  body.style.cssText = "font-size:14px;line-height:1.45;color:#cbd5e1;word-break:break-word;";

  const statusEl = document.createElement("div");
  statusEl.style.cssText = "font-size:12px;color:#f87171;min-height:16px;display:none;";

  const actions = document.createElement("div");
  actions.style.cssText = "display:flex;justify-content:flex-end;gap:8px;margin-top:6px;";

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.textContent = t("btn.close");
  closeBtn.style.cssText =
    "background:#1e293b;color:#f8fafc;border:1px solid #475569;padding:7px 14px;border-radius:8px;cursor:pointer;font-weight:600;";
  closeBtn.onclick = () => backdrop.remove();

  const hasValidId = fromId !== undefined && fromId !== null && Number.isFinite(Number(fromId));
  let replyInput = null;
  let replyBtn = null;

  const sendReply = async () => {
    if (!hasValidId || !replyBtn) return;
    const inv = resolveInvoke();
    if (!inv) {
      statusEl.textContent = t("poke.errNoTauri");
      statusEl.style.display = "block";
      return;
    }
    const text = (replyInput?.value || "").trim() || t("poke.defaultReply");
    replyBtn.disabled = true;
    if (replyInput) replyInput.disabled = true;
    statusEl.style.display = "none";
    try {
      await inv("poke_user", { targetUserId: Number(fromId), message: text });
      appendPokeEventToUi(t("poke.eventReply", { nick: fromNick, msg: text }), "out");
      backdrop.remove();
    } catch (err) {
      console.error("[poke] reply failed:", err);
      appendPokeEventToUi(t("poke.eventErr", { nick: fromNick, err: String(err) }), "err");
      statusEl.textContent = t("poke.sendErr", { err: String(err) });
      statusEl.style.display = "block";
      replyBtn.disabled = false;
      if (replyInput) replyInput.disabled = false;
    }
  };

  if (hasValidId) {
    replyInput = document.createElement("input");
    replyInput.type = "text";
    replyInput.placeholder = t("poke.replyPlaceholder");
    replyInput.maxLength = 200;
    replyInput.style.cssText =
      "width:100%;box-sizing:border-box;background:#020617;color:#f8fafc;border:1px solid #334155;border-radius:8px;padding:9px 12px;font-size:13px;outline:none;";
    replyInput.onkeydown = (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        sendReply();
      }
    };

    replyBtn = document.createElement("button");
    replyBtn.type = "button";
    replyBtn.textContent = t("poke.replyBtn");
    replyBtn.style.cssText =
      "background:#0284c7;color:#fff;border:0;padding:7px 14px;border-radius:8px;cursor:pointer;font-weight:600;";
    replyBtn.onclick = sendReply;

    actions.append(replyBtn);
  }

  actions.append(closeBtn);
  card.append(title, body);
  if (replyInput) card.append(replyInput);
  card.append(statusEl, actions);
  backdrop.append(card);
  document.body.append(backdrop);
  if (replyInput) replyInput.focus();
}

// === Screen sharing ===
(function initScreenShare() {
  const getInvoke = () => window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke ?? window.__TAURI_INTERNALS__?.invoke ?? null;
  const getListen = () => window.__TAURI__?.event?.listen;
  const button = document.getElementById("screen-share-btn");
  const overlay = document.getElementById("screen-share-overlay");
  const image = document.getElementById("screen-share-image");
  const title = document.getElementById("screen-share-title");
  const closeButton = document.getElementById("screen-share-close");
  const fullscreenButton = document.getElementById("screen-share-fullscreen");
  let stream = null;
  let video = null;
  let canvas = null;
  let timer = null;
  let audioContext = null;
  let audioProcessor = null;
  let audioSource = null;
  let receiveAudioContext = null;
  let receiveAudioNextTime = 0;
  let audioSequence = 0;
  let audioQueue = new Float32Array(0);
  let shareId = null;
  let sequence = 0;

  function stopSharing() {
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
    if (audioProcessor) {
      audioProcessor.disconnect();
      audioProcessor = null;
    }
    if (audioSource) {
      audioSource.disconnect();
      audioSource = null;
    }
    if (audioContext) {
      audioContext.close().catch(() => {});
      audioContext = null;
    }
    if (stream) {
      stream.getTracks().forEach(track => track.stop());
      stream = null;
    }
    if (shareId !== null) {
      getInvoke()?.("stop_screen_share", { shareId }).catch(console.error);
      shareId = null;
    }
    if (button) {
      button.classList.remove("active");
      button.setAttribute("aria-pressed", "false");
    }
  }

  async function startSharing() {
    const inv = getInvoke();
    if (state.screenShare?.enabled === false) {
      alert(t("screenShare.disabledByServer"));
      return;
    }
    if (!inv) {
      alert(t("screenShare.desktopOnly"));
      return;
    }
    if (!navigator.mediaDevices?.getDisplayMedia) {
      alert(t("screenShare.unsupported"));
      return;
    }
    try {
      stream = await navigator.mediaDevices.getDisplayMedia({
        video: { frameRate: { ideal: state.screenShare?.maxFps || 30, max: state.screenShare?.maxFps || 30 } },
        audio: true,
      });
      const videoTrack = stream.getVideoTracks()[0];
      if (!videoTrack) throw new Error(t("screenShare.noVideo"));

      shareId = (Date.now() & 0x7fffffff) * 1000 + Math.floor(Math.random() * 1000);
      sequence = 0;
      await inv("start_screen_share", { shareId });

      video = document.createElement("video");
      video.srcObject = stream;
      video.muted = true;
      video.playsInline = true;
      await video.play();
      canvas = document.createElement("canvas");

      const appAudioTrack = stream.getAudioTracks()[0];
      const hasAppAudio = !!appAudioTrack;
      if (appAudioTrack) {
        audioContext = new (window.AudioContext || window.webkitAudioContext)({ sampleRate: 48000 });
        const audioDestination = audioContext.createMediaStreamSource(
          new MediaStream([appAudioTrack])
        );
        audioSource = audioDestination;
        audioProcessor = audioContext.createScriptProcessor(4096, 1, 1);
        audioProcessor.onaudioprocess = (event) => {
          if (shareId === null) return;
          const input = event.inputBuffer.getChannelData(0);
          const combined = new Float32Array(audioQueue.length + input.length);
          combined.set(audioQueue);
          combined.set(input, audioQueue.length);
          audioQueue = combined;

          while (audioQueue.length >= 960) {
            const pcm = audioQueue.slice(0, 960);
            audioQueue = audioQueue.slice(960);
            const bytes = new Uint8Array(960 * 2);
            const view = new DataView(bytes.buffer);
            for (let i = 0; i < pcm.length; i++) {
              const sample = Math.max(-1, Math.min(1, pcm[i]));
              view.setInt16(i * 2, sample < 0 ? sample * 32768 : sample * 32767, true);
            }
            let binary = "";
            for (let i = 0; i < bytes.length; i += 8192) {
              binary += String.fromCharCode(...bytes.subarray(i, i + 8192));
            }
            inv("send_screen_audio_frame", {
              shareId,
              sequence: audioSequence++,
              sampleRate: 48000,
              pcmS16leBase64: btoa(binary),
            }).catch(console.error);
          }
        };
        audioSource.connect(audioProcessor);
        audioProcessor.connect(audioContext.destination);
      }
      const settings = videoTrack.getSettings();
      const fps = Math.max(1, Math.min(state.screenShare?.maxFps || 30, Number(settings.frameRate) || 30));
      timer = setInterval(async () => {
        if (!video || video.readyState < 2 || shareId === null) return;
        const sourceWidth = video.videoWidth || settings.width || 1920;
        const sourceHeight = video.videoHeight || settings.height || 1080;
        const maxWidth = state.screenShare?.maxWidth || 1920;
        const maxHeight = state.screenShare?.maxHeight || 1080;
        const scale = Math.min(1, maxWidth / sourceWidth, maxHeight / sourceHeight);
        const width = Math.max(640, Math.round(sourceWidth * scale));
        const height = Math.max(360, Math.round(sourceHeight * scale));
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d", { alpha: false });
        ctx.drawImage(video, 0, 0, width, height);
        const dataUrl = canvas.toDataURL("image/jpeg", 0.72);
        const comma = dataUrl.indexOf(",");
        if (comma < 0) return;
        const payload = dataUrl.slice(comma + 1);
        if (payload.length > 2_800_000) return;
        await inv("send_screen_frame", {
          shareId,
          sequence: sequence++,
          mime: "image/jpeg",
          width,
          height,
          dataBase64: payload,
          hasAppAudio,
        }).catch(console.error);
      }, Math.round(1000 / fps));

      videoTrack.onended = stopSharing;
      button?.classList.add("active");
      button?.setAttribute("aria-pressed", "true");
    } catch (err) {
      stopSharing();
      console.error("[screen-share] start failed:", err);
      alert(t("screenShare.startFailed", { error: err?.message || err }));
    }
  }

  button?.addEventListener("click", () => {
    if (stream) stopSharing();
    else startSharing();
  });
  closeButton?.addEventListener("click", () => {
    overlay?.classList.add("hidden");
  });
  fullscreenButton?.addEventListener("click", async () => {
    try {
      if (overlay?.requestFullscreen) await overlay.requestFullscreen();
      else if (overlay?.webkitRequestFullscreen) overlay.webkitRequestFullscreen();
    } catch (err) {
      console.error("[screen-share] fullscreen failed:", err);
    }
  });

  const listen = getListen();
  if (listen) {
    listen("squad:screen-share-started", ({ payload }) => {
      if (!payload) return;
      if (title) title.textContent = t("screenShare.sharingFrom", {
        nick: payload.senderNick || "#" + payload.senderId,
      });
    });
    listen("squad:screen-frame", ({ payload }) => {
      if (!payload?.dataBase64 || !image || !overlay) return;
      image.src = `data:${payload.mime || "image/jpeg"};base64,${payload.dataBase64}`;
      overlay.classList.remove("hidden");
    });
    listen("squad:screen-audio-frame", ({ payload }) => {
      if (!payload?.pcmS16leBase64) return;
      try {
        if (!receiveAudioContext) {
          receiveAudioContext = new (window.AudioContext || window.webkitAudioContext)();
          receiveAudioNextTime = receiveAudioContext.currentTime;
        }
        if (receiveAudioContext.state === "suspended") receiveAudioContext.resume();
        const binary = atob(payload.pcmS16leBase64);
        const bytes = new Uint8Array(binary.length);
        for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
        const view = new DataView(bytes.buffer);
        const sampleCount = Math.floor(bytes.length / 2);
        const buffer = receiveAudioContext.createBuffer(1, sampleCount, payload.sampleRate || 48000);
        const samples = buffer.getChannelData(0);
        for (let i = 0; i < sampleCount; i++) {
          const value = view.getInt16(i * 2, true);
          samples[i] = value / (value < 0 ? 32768 : 32767);
        }
        const source = receiveAudioContext.createBufferSource();
        source.buffer = buffer;
        source.connect(receiveAudioContext.destination);
        const now = receiveAudioContext.currentTime;
        if (receiveAudioNextTime < now) receiveAudioNextTime = now;
        source.start(receiveAudioNextTime);
        receiveAudioNextTime += buffer.duration;
      } catch (err) {
        console.error("[screen-share] audio playback failed:", err);
      }
    });
    listen("squad:screen-share-stopped", () => {
      overlay?.classList.add("hidden");
      if (image) image.removeAttribute("src");
    });
  }
})();