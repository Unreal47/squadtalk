const invoke = window.__TAURI__?.core?.invoke;
const FAV_KEY = "va_favorites_v1";
const AUDIO_KEY = "va_audio_settings_v1";
const PROFILE_KEY = "va_profile_v1";
const FRIENDS_KEY = "va_friends_v1";
const BLOCKED_KEY = "va_blocked_v1";
const AVATAR_KEY = "va_self_avatar_v1";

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
    screenShare: { enabled: true, maxWidth: 1920, maxHeight: 1080, maxFps: 60, maxQuality: 90, maxBandwidthMbps: 25 },
    isSharingScreen: false,
    watchingScreenSenderId: null,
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
    screenShareQuality: document.getElementById("screen-share-quality"),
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

function localizeMessage(text) {
    return window.SquadI18n?.localizeMessage(text) ?? text;
}

function pushLocalLog(kind, text) {
    state.logs.push({ time: fmtTime(), kind, text: localizeMessage(text) });
    if (state.logs.length > 200) state.logs.shift();
    if (state.activeTab === "events") renderBottom();
}
