import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("../ui/app.js", import.meta.url), "utf8");

function element() {
    const classes = new Set();
    return {
        value: "",
        checked: false,
        classList: {
            add: (value) => classes.add(value),
            remove: (value) => classes.delete(value),
            contains: (value) => classes.has(value),
        },
        appendChild() {},
    };
}

test("channel edit and permissions open the correct form", () => {
    const names = [
        "channelTitle", "channelSubmit", "channelPermissions", "chName", "chDesc",
        "chPass", "chLimit", "chRole", "chParent", "permCanJoin", "permCanSpeak",
        "permCanChat", "permCanMute", "permCanMove", "permCanManage",
        "adminPanelModal", "channelModal",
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
});

test("owner role comes from the current user and actions wait for matching confirmation", async () => {
    let actions = 0;
    const users = [{ userId: 1, role: "owner", roomId: 1 }];
    const snap = {
        connected: true, userId: 1, roomId: 1, isAdmin: true, users, channels: [],
        peerLevels: [], logs: [], chatVersion: 1, adminConfirmSeq: 0, lastError: null,
    };
    const state = {
        connected: true, userId: 1, roomId: 1, users, audio: {}, chatVersion: 1,
        adminConfirmSeq: 0, adminConfirmWaiting: true, pendingAdminConfirmOperation: "set_role:2:moderator",
        pendingAdminConfirmAction: () => { actions += 1; }, lastLogSeq: 0, lastError: null,
    };
    const context = vm.createContext({
        state, els: {}, invoke: async () => snap, Number, Map, Set,
        clearAdminConfirmation: () => { state.adminConfirmWaiting = false; },
        renderTopbar() {}, renderTree() {}, renderDetails() {}, pushLocalLog(_kind, text) { throw new Error(text); },
    });
    vm.runInContext(source.slice(source.indexOf("let polling = false;"), source.indexOf("\nrenderFavorites();", source.indexOf("let polling = false;"))), context);
    await context.pollState();
    assert.equal(state.role, "owner");
    assert.equal(actions, 0);
    snap.adminConfirmSeq = 1;
    snap.adminConfirmOperation = "another_operation";
    await context.pollState();
    assert.equal(actions, 0);
    snap.adminConfirmSeq = 2;
    snap.adminConfirmOperation = "set_role:2:moderator";
    await context.pollState();
    assert.equal(actions, 1);
    await context.pollState();
    assert.equal(actions, 1);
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
