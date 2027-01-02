/* ===== Główna pętla aplikacji, połączenie i zdarzenia bazowe ===== */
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
els.muteBtn.addEventListener("click", toggleMute);
els.deafenBtn.addEventListener("click", toggleDeafen);
els.settingsBtn.addEventListener("click", openSettingsModal);
els.txModeChip.addEventListener("click", openSettingsModal);
els.newChannelBtn.addEventListener("click", openChannelModal);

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
        document.getElementById("screen-share-modal")?.classList.add("hidden");
        window.squadScreenShare?.handleEscape();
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
                globalThis.squadScreenShare?.onRoomChanged();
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
            globalThis.squadScreenShare?.onDisconnected();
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

window.addEventListener("squad:lang-changed", () => {
    window.SquadI18n?.applyI18nDom?.();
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