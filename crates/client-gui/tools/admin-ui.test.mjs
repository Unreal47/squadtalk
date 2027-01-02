import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = [
    "state.js",
    "audio.js",
    "favorites.js",
    "admin.js",
    "ui-render.js",
    "app.js",
    "soundboard.js",
    "p2p.js",
    "updater.js",
    "poke.js",
    "screen-share.js",
].map((file) => readFileSync(new URL(`../ui/${file}`, import.meta.url), "utf8")).join("\n");

function element() {
    const classes = new Set();
    const handlers = {};
    return {
        value: "",
        checked: false,
        children: [],
        handlers,
        classList: {
            add: (value) => classes.add(value),
            remove: (value) => classes.delete(value),
            contains: (value) => classes.has(value),
        },
        appendChild(child) { this.children.push(child); },
        append(...children) { this.children.push(...children); },
        addEventListener(event, handler) { handlers[event] = handler; },
        focus() {},
    };
}

test("channel edit and permissions open the correct form", () => {
    const names = [
        "channelTitle", "channelSubmit", "channelPermissions", "chName", "chDesc",
        "chPass", "chLimit", "chRole", "chParent", "permCanJoin", "permCanSpeak",
        "permCanChat", "permCanMute", "permCanMove", "permCanManage",
        "adminPanelModal", "channelModal", "channelBasicFields",
    ];
    const els = Object.fromEntries(names.map((name) => [name, element()]));
    const state = { channels: [], pendingChannelEditId: null, pendingPermissionChannelId: null };
    const context = vm.createContext({ state, els, document: { createElement: element }, t: (key) => key });
    vm.runInContext(source.slice(source.indexOf("function openChannelEditModal("), source.indexOf("function openChannelModal(")), context);
    const channel = {
        id: 2, name: "Team", minRole: "administrator",
        permissions: { canJoin: true, canSpeak: true, canChat: false, canMute: false, canMove: false, canManage: false },
    };
    context.openChannelEditModal(channel);
    assert.equal(state.pendingChannelEditId, 2);
    assert.equal(els.chRole.value, "administrator");
    assert.equal(els.channelPermissions.classList.contains("hidden"), true);
    assert.equal(els.adminPanelModal.classList.contains("hidden"), true);

    context.openChannelPermissionsModal(channel);
    assert.equal(state.pendingChannelEditId, null);
    assert.equal(state.pendingPermissionChannelId, 2);
    assert.equal(els.permCanChat.checked, false);
    assert.equal(els.channelPermissions.classList.contains("hidden"), false);
    assert.equal(els.channelBasicFields.classList.contains("hidden"), true);
});

test("subchannels are listed directly under their parent", () => {
    const context = vm.createContext({});
    vm.runInContext(source.slice(source.indexOf("function channelsInTreeOrder("), source.indexOf("function createRoleBadge(")), context);
    const order = context.channelsInTreeOrder([
        { id: 1 }, { id: 2 }, { id: 3 }, { id: 4, parentId: 2 }, { id: 5, parentId: 99 },
    ]);
    assert.equal(order.map((channel) => channel.id).join(), "1,2,4,3,5");
});

test("owner role comes from the current user", async () => {
    const users = [{ userId: 1, role: "owner", roomId: 1 }];
    const snap = {
        connected: true, userId: 1, roomId: 1, isAdmin: true, users, channels: [],
        peerLevels: [], logs: [], chatVersion: 1, lastError: null,
    };
    const state = {
        connected: true, userId: 1, roomId: 1, users, audio: {}, chatVersion: 1,
        lastLogSeq: 0, lastError: null,
    };
    const context = vm.createContext({
        state, els: { adminPanelModal: { classList: { contains: () => true } } }, invoke: async () => snap, Number, Map, Set,
        renderTopbar() {}, renderTree() {}, renderDetails() {}, triggerSfx() {},
        pushLocalLog(_kind, text) { throw new Error(text); },
    });
    vm.runInContext(source.slice(source.indexOf("function canViewChannelMembers("), source.indexOf("function applySelectionClasses(")), context);
    vm.runInContext(source.slice(source.indexOf("let polling = false;"), source.indexOf("\nrenderFavorites();", source.indexOf("let polling = false;"))), context);
    await context.pollState();
    assert.equal(state.role, "owner");
});

test("guest sees channels but not members above their role, even with an older server", async () => {
    const users = [
        { userId: 1, role: "user", roomId: 1 },
        { userId: 2, role: "moderator", roomId: 3 },
    ];
    const snap = {
        connected: true, userId: 1, roomId: 1, users,
        channels: [{ id: 1, minRole: "user" }, { id: 3, minRole: "moderator" }],
        peerLevels: [], logs: [], chatVersion: 1, lastError: null,
    };
    const state = {
        connected: true, userId: 1, roomId: 1, users: [users[0]], audio: {}, chatVersion: 1,
        lastLogSeq: 0, lastError: null,
    };
    const context = vm.createContext({
        state, els: { adminPanelModal: { classList: { contains: () => true } } }, invoke: async () => snap, Number, Map, Set,
        renderTopbar() {}, renderTree() {}, renderDetails() {}, triggerSfx() {},
        pushLocalLog(_kind, text) { throw new Error(text); },
    });
    vm.runInContext(source.slice(source.indexOf("function canViewChannelMembers("), source.indexOf("function applySelectionClasses(")), context);
    vm.runInContext(source.slice(source.indexOf("let polling = false;"), source.indexOf("\nrenderFavorites();", source.indexOf("let polling = false;"))), context);
    await context.pollState();
    assert.equal(state.channels.length, 2);
    assert.equal(state.users.length, 1);
    assert.equal(context.canViewChannelMembers(state.channels[1]), false);
    assert.equal(context.hasHiddenChannelMembers(), true);
    snap.users[0].role = "moderator";
    await context.pollState();
    assert.equal(state.users.length, 2);
    assert.equal(context.canViewChannelMembers(state.channels[1]), true);
});

test("channel membership visibility accepts either role or group", () => {
    const state = { role: "user", userGroups: ["member"], channels: [] };
    const context = vm.createContext({ state });
    vm.runInContext(source.slice(source.indexOf("function canViewChannelMembers("), source.indexOf("function applySelectionClasses(")), context);
    const channel = { minRole: "moderator", allowedGroups: ["member"] };
    assert.equal(context.canViewChannelMembers(channel), true);
    state.userGroups = [];
    assert.equal(context.canViewChannelMembers(channel), false);
    state.role = "moderator";
    assert.equal(context.canViewChannelMembers(channel), true);
});

test("group editor displays and preserves configured permissions", () => {
    const state = { role: "owner", effectivePermissions: [], editingGroupId: "" };
    const els = { groupNameInput: element(), groupPermissions: element(), groupModal: element() };
    const context = vm.createContext({ state, els, document: { createElement: element }, t: (key) => key });
    vm.runInContext(source.slice(source.indexOf("function hasPermission("), source.indexOf("function openAdminPanel(")), context);
    context.openGroupEditor({ id: "member", name: "Member", permissions: ["join", "kick"] });
    assert.equal(state.editingGroupId, "member");
    assert.equal(els.groupNameInput.value, "Member");
    const checked = els.groupPermissions.children.flatMap((fieldset) => fieldset.children.slice(1))
        .filter((label) => label.children[0].checked)
        .map((label) => label.children[0].value);
    assert.deepEqual(checked, ["join", "kick"]);
    assert.equal(els.groupModal.classList.contains("hidden"), false);
});

test("owner changes a role without a token prompt", () => {
    const calls = [];
    const state = {
        role: "owner", userId: 1, channels: [], groups: [],
        users: [{ userId: 1, role: "owner" }, { userId: 2, role: "user", nick: "Other" }],
    };
    const names = ["rotateAdminTokenBtn", "checkServerUpdateBtn", "adminUserRoleList",
        "adminChannelRoleList", "adminAuditList", "adminPanelModal"];
    const els = Object.fromEntries(names.map((name) => [name, element()]));
    const context = vm.createContext({
        state, els, document: { createElement: element }, window: { confirm: () => true },
        t: (key) => key,
        hasPermission: () => true,
        invoke: (cmd, args) => { calls.push({ cmd, args }); return Promise.resolve(); },
    });
    vm.runInContext(source.slice(source.indexOf("function openAdminPanel("), source.indexOf("function openChannelEditModal(")), context);
    context.openAdminPanel();
    const select = els.adminUserRoleList.children[0].children[1];
    select.value = "moderator";
    select.handlers.change();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].cmd, "set_user_role");
    assert.equal(calls[0].args.targetUserId, 2);
    assert.equal(calls[0].args.role, "moderator");
});

test("switching channels only asks for a password when needed", () => {
    const calls = [];
    const state = { connected: true, isAdmin: false };
    const els = { pwTitle: element(), pwInput: element(), pwModal: element() };
    els.pwInput.focus = () => {};
    const context = vm.createContext({
        state, els, t: (key) => key,
        invoke: (cmd, args) => { calls.push({ cmd, args }); return Promise.resolve(); },
    });
    vm.runInContext(source.slice(source.indexOf("function requestSwitchRoom("), source.indexOf("async function doConnect(")), context);
    context.requestSwitchRoom({ id: 2, hasPassword: false });
    assert.equal(calls.length, 1);
    assert.equal(calls[0].cmd, "switch_room");
    assert.equal(calls[0].args.roomId, 2);
    assert.equal(calls[0].args.password, null);
    assert.equal("inviteCode" in calls[0].args, false);
    context.requestSwitchRoom({ id: 3, name: "Private", hasPassword: true });
    assert.equal(state.pendingPasswordRoom, 3);
    assert.equal(calls.length, 1);
});

test("favorite rows connect on click and edit on context menu", () => {
    const calls = [];
    const fav = { addr: "demo.example:9988", nick: "Demo" };
    const context = vm.createContext({
        state: { favorites: [fav] },
        els: {
            favList: element(),
        },
        document: {
            createElement: () => {
                const value = element();
                value.classList.toggle = () => {};
                value.setAttribute = () => {};
                return value;
            },
        },
        t: (key) => key,
        connectFavorite: (item) => calls.push(["connect", item]),
        openFavoriteModal: (item) => calls.push(["edit", item]),
    });
    vm.runInContext(
        source.slice(source.indexOf("function renderFavorites("), source.indexOf("async function connectFavorite(")),
        context
    );
    context.renderFavorites();
    const chip = context.els.favList.children[0];
    chip.handlers.click();
    chip.handlers.contextmenu({ preventDefault() {}, stopPropagation() {} });
    assert.deepEqual(calls, [["connect", fav], ["edit", fav]]);
});

test("selecting a different favorite reconnects immediately", async () => {
    const calls = [];
    const favorite = { addr: "other.example:9988", nick: "Other", password: "secret" };
    const state = { connected: true, connecting: false, serverAddr: "old.example:9988" };
    const els = {
        serverInput: element(),
        nickInput: element(),
        serverPasswordInput: element(),
        savePasswordChk: element(),
    };
    els.nickInput.value = "Alex";
    const context = vm.createContext({
        state,
        els,
        doDisconnect: async () => calls.push("disconnect"),
        doConnect: async (fingerprint) => calls.push(["connect", fingerprint]),
        renderTopbar() {},
    });
    vm.runInContext(
        source.slice(source.indexOf("async function connectFavorite("), source.indexOf("function openFavoriteModal(")),
        context
    );
    await context.connectFavorite(favorite);
    assert.deepEqual(calls, ["disconnect", ["connect", null]]);
    assert.equal(els.serverInput.value, favorite.addr);
    assert.equal(state.connected, false);
});

test("channel context menu exposes edit for authorized users", () => {
    const state = {
        roomId: 1,
        role: "administrator",
    };
    const channel = { id: 2, name: "Team", isDefault: false };
    const context = vm.createContext({
        state,
        getChannel: () => channel,
        hasPermission: (permission) => permission === "editChannel",
        t: (key) => key,
        requestSwitchRoom() {},
        openChannelEditModal() {},
        pushLocalLog() {},
        navigator: {},
    });
    vm.runInContext(
        source.slice(source.indexOf("function buildContextMenuForRow("), source.indexOf("document.addEventListener(\"contextmenu\"")),
        context
    );
    const menu = context.buildContextMenuForRow("channel", channel.id);
    assert.equal(menu.items.some((item) => item.label === "admin.edit"), true);
});

test("screen share preview stays closed when dismissed and live badge appears in tree", async () => {
    const listeners = {};
    const invoked = [];
    const elements = new Map();
    const makeEl = (id) => {
        const el = element();
        el.id = id;
        el.style = {};
        el.dataset = {};
        el.width = 0;
        el.height = 0;
        el.classList.toggle = (cls, force) => {
            if (force === undefined) {
                if (el.classList.contains(cls)) el.classList.remove(cls);
                else el.classList.add(cls);
            } else if (force) el.classList.add(cls);
            else el.classList.remove(cls);
        };
        el.setAttribute = () => {};
        el.querySelector = () => makeEl(`${id}-span`);
        el.getContext = () => ({ drawImage() {}, clearRect() {} });
        return el;
    };
    for (const id of [
        "screen-share-btn", "screen-share-modal", "screen-share-form", "screen-share-limits-info",
        "share-res-select", "share-fps-select", "share-audio-mode", "share-audio-app-row",
        "share-audio-app", "share-audio-refresh", "screen-share-overlay", "screen-share-canvas",
        "screen-share-title", "screen-share-meta", "screen-share-volume", "screen-share-volume-val",
        "screen-share-close", "screen-share-fullscreen",
    ]) {
        const el = makeEl(id);
        if (id === "screen-share-overlay") el.classList.add("hidden");
        elements.set(id, el);
    }

    const frame = new ArrayBuffer(24);
    const view = new DataView(frame);
    view.setBigUint64(0, 42n, false);
    view.setUint32(8, 2, false);
    view.setUint32(12, 0, false);
    view.setUint16(16, 1280, false);
    view.setUint16(18, 720, false);
    view.setUint8(20, 1);
    const frameQueue = [frame];

    const state = {
        connected: true,
        userId: 1,
        roomId: 1,
        role: "user",
        userGroups: [],
        channels: [{ id: 1, name: "Lobby", minRole: "user", allowedGroups: [] }],
        users: [
            { userId: 1, nick: "Me", roomId: 1, screenSharing: false },
            { userId: 2, nick: "Peer", roomId: 1, screenSharing: true },
        ],
        selected: { kind: "channel", id: 1 },
        screenShare: { enabled: true, maxWidth: 1920, maxHeight: 1080, maxFps: 60, maxQuality: 90, maxBandwidthMbps: 25 },
        isSharingScreen: false,
        watchingScreenSenderId: null,
        lastTreeSig: "",
    };

    const windowObj = {
        __TAURI__: {
            core: {
                invoke: async (cmd, args) => {
                    invoked.push([cmd, args]);
                    if (cmd === "take_screen_frame") return frameQueue.shift() || new ArrayBuffer(0);
                    return null;
                },
            },
            event: {
                listen: (name, fn) => { listeners[name] = fn; },
            },
        },
        addEventListener() {},
    };

    const context = vm.createContext({
        state,
        window: windowObj,
        globalThis: windowObj,
        document: {
            getElementById: (id) => elements.get(id) || makeEl(id),
            addEventListener() {},
            fullscreenElement: null,
            createElement: () => makeEl("dyn"),
        },
        performance: { now: () => 1000 },
        Blob: class { constructor(parts) { this.size = parts[0].byteLength; } },
        createImageBitmap: async () => ({ close() {} }),
        ArrayBuffer,
        DataView,
        Uint8Array,
        BigInt,
        Map,
        Set,
        renderDetails() {},
        getUser: (uid) => state.users.find((u) => u.userId === uid),
        t: (key) => key,
    });

    vm.runInContext(source.slice(source.indexOf("// === Screen sharing ===")), context);

    // Frame opens preview for peer #2.
    await listeners["squad:screen-frame-ready"]({ payload: { shareId: 42, senderId: 2 } });
    assert.equal(elements.get("screen-share-overlay").classList.contains("hidden"), false);

    // Clicking Close hides preview and stops watching audio.
    elements.get("screen-share-close").handlers.click({ stopPropagation() {} });
    assert.equal(elements.get("screen-share-overlay").classList.contains("hidden"), true);
    assert.equal(invoked.some(([cmd, args]) => cmd === "watch_screen_share" && args?.senderId === null), true);

    // Subsequent frames from dismissed peer #2 must NOT reopen the preview.
    frameQueue.push(frame);
    const callsBefore = invoked.length;
    await listeners["squad:screen-frame-ready"]({ payload: { shareId: 42, senderId: 2 } });
    assert.equal(elements.get("screen-share-overlay").classList.contains("hidden"), true);
    assert.equal(invoked.length, callsBefore);

    // Re-watching explicitly opens the preview again.
    windowObj.squadScreenShare.watchPeer(2, "Peer");
    assert.equal(elements.get("screen-share-overlay").classList.contains("hidden"), false);

    // Tree renders LIVE badge on sharing peer #2.
    const treeEl = makeEl("tree");
    treeEl.querySelectorAll = () => [];
    const treeCtx = vm.createContext({
        state,
        els: { tree: treeEl },
        window: windowObj,
        document: {
            createElement: () => makeEl("tree-dyn"),
        },
        channelsInTreeOrder: (chs) => chs,
        canViewChannelMembers: () => true,
        hasHiddenChannelMembers: () => false,
        applyAvatarElement() {},
        createRoleBadge: () => null,
        applySelectionClasses() {},
        updateSpeakingIndicators() {},
        renderDetails() {},
        t: (key) => key,
    });
    vm.runInContext(
        source.slice(source.indexOf("function treeSignature("), source.indexOf("function updateSpeakingIndicators(")),
        treeCtx
    );
    treeCtx.renderTree(true);
    const peerRow = treeEl.children.find((c) => c.dataset?.selId === "2");
    const badges = peerRow.children[2];
    assert.equal(badges.children.some((b) => b.className === "row-live"), true);
});

test("H.264 Annex-B parser and WebCodecs decoder decode keyframes and request keyframe on gap", async () => {
    const listeners = {};
    const invoked = [];
    const decodedChunks = [];
    const configuredCodecs = [];
    const elements = new Map();
    const makeEl = (id) => {
        const el = element();
        el.id = id;
        el.style = {};
        el.dataset = {};
        el.width = 0;
        el.height = 0;
        el.classList.toggle = (cls, force) => {
            if (force === undefined) {
                if (el.classList.contains(cls)) el.classList.remove(cls);
                else el.classList.add(cls);
            } else if (force) el.classList.add(cls);
            else el.classList.remove(cls);
        };
        el.setAttribute = () => {};
        el.querySelector = () => makeEl(`${id}-span`);
        el.getContext = () => ({ drawImage() {}, clearRect() {} });
        return el;
    };
    for (const id of [
        "screen-share-btn", "screen-share-modal", "screen-share-form", "screen-share-limits-info",
        "share-source-select", "share-source-refresh", "share-res-select", "share-fps-select",
        "share-audio-mode", "share-audio-app-row", "share-audio-app", "share-audio-refresh",
        "screen-share-overlay", "screen-share-canvas", "screen-share-title", "screen-share-meta",
        "screen-share-volume", "screen-share-volume-val", "screen-share-close", "screen-share-fullscreen",
    ]) {
        const el = makeEl(id);
        if (id === "screen-share-overlay") el.classList.add("hidden");
        elements.set(id, el);
    }

    const frameQueue = [];
    const mkH264Frame = (seq, codec, payloadBytes) => {
        const buf = new ArrayBuffer(21 + payloadBytes.length);
        const view = new DataView(buf);
        view.setBigUint64(0, 77n, false);
        view.setUint32(8, 2, false);
        view.setUint32(12, seq, false);
        view.setUint16(16, 1920, false);
        view.setUint16(18, 1080, false);
        view.setUint8(20, codec);
        new Uint8Array(buf, 21).set(payloadBytes);
        return buf;
    };

    const state = {
        connected: true,
        userId: 1,
        roomId: 1,
        role: "user",
        userGroups: [],
        channels: [{ id: 1, name: "Lobby", minRole: "user", allowedGroups: [] }],
        users: [
            { userId: 1, nick: "Me", roomId: 1, screenSharing: false },
            { userId: 2, nick: "Peer", roomId: 1, screenSharing: true },
        ],
        selected: { kind: "channel", id: 1 },
        screenShare: { enabled: true, maxWidth: 1920, maxHeight: 1080, maxFps: 60, maxQuality: 90, maxBandwidthMbps: 25 },
        isSharingScreen: false,
        watchingScreenSenderId: null,
    };

    let nowMs = 1000;
    const windowObj = {
        __TAURI__: {
            core: {
                invoke: async (cmd, args) => {
                    invoked.push([cmd, args]);
                    if (cmd === "take_screen_frame") return frameQueue.shift() || new ArrayBuffer(0);
                    return null;
                },
            },
            event: {
                listen: (name, fn) => { listeners[name] = fn; },
            },
        },
        addEventListener() {},
    };

    class MockVideoDecoder {
        constructor(init) {
            this.init = init;
            this.state = "unconfigured";
            this.decodeQueueSize = 0;
        }
        configure(cfg) {
            configuredCodecs.push(cfg.codec);
            this.state = "configured";
        }
        decode(chunk) {
            decodedChunks.push(chunk.type);
            this.init.output({
                displayWidth: 1920,
                displayHeight: 1080,
                close() {},
            });
        }
        close() {
            this.state = "closed";
        }
    }

    class MockEncodedVideoChunk {
        constructor(init) {
            this.type = init.type;
            this.timestamp = init.timestamp;
            this.data = init.data;
        }
    }

    const context = vm.createContext({
        state,
        window: windowObj,
        globalThis: windowObj,
        document: {
            getElementById: (id) => elements.get(id) || makeEl(id),
            addEventListener() {},
            fullscreenElement: null,
            createElement: () => makeEl("dyn"),
        },
        performance: { now: () => nowMs },
        VideoDecoder: MockVideoDecoder,
        EncodedVideoChunk: MockEncodedVideoChunk,
        ArrayBuffer,
        DataView,
        Uint8Array,
        BigInt,
        Map,
        Set,
        renderDetails() {},
        getUser: (uid) => state.users.find((u) => u.userId === uid),
        t: (key) => key,
    });

    vm.runInContext(source.slice(source.indexOf("// === Screen sharing ===")), context);

    // SPS Main Profile Level 4.2 (0x4D, 0x40, 0x2A) with 4-byte Annex-B start code
    const spsKeyPayload = new Uint8Array([0, 0, 0, 1, 0x67, 0x4D, 0x40, 0x2A, 0x99, 0, 0, 0, 1, 0x65, 0x88]);
    assert.equal(windowObj.squadScreenShare.parseH264CodecFromAnnexB(spsKeyPayload), "avc1.4D402A");

    // 1. Delta before keyframe triggers request_screen_keyframe and is skipped
    frameQueue.push(mkH264Frame(0, 4, new Uint8Array([0, 0, 0, 1, 0x41, 0x01])));
    await listeners["squad:screen-frame-ready"]({ payload: { shareId: 77, senderId: 2 } });
    assert.equal(decodedChunks.length, 0);
    assert.equal(invoked.some(([cmd, args]) => cmd === "request_screen_keyframe" && args?.targetUserId === 2), true);

    // 2. Keyframe + sequential delta decode cleanly
    nowMs += 1000;
    frameQueue.push(mkH264Frame(1, 3, spsKeyPayload));
    frameQueue.push(mkH264Frame(2, 4, new Uint8Array([0, 0, 0, 1, 0x41, 0x02])));
    await listeners["squad:screen-frame-ready"]({ payload: { shareId: 77, senderId: 2 } });
    assert.deepEqual(configuredCodecs, ["avc1.4D402A"]);
    assert.deepEqual(decodedChunks, ["key", "delta"]);

    // 3. Sequence gap (seq 5 instead of 3) stops feeding broken deltas and requests a keyframe
    const kfReqCountBefore = invoked.filter(([cmd]) => cmd === "request_screen_keyframe").length;
    frameQueue.push(mkH264Frame(5, 4, new Uint8Array([0, 0, 0, 1, 0x41, 0x03])));
    await listeners["squad:screen-frame-ready"]({ payload: { shareId: 77, senderId: 2 } });
    assert.equal(decodedChunks.length, 2);
    const kfReqCountAfter = invoked.filter(([cmd]) => cmd === "request_screen_keyframe").length;
    assert.equal(kfReqCountAfter, kfReqCountBefore + 1);
});
