/* ===== Renderowanie interfejsu i menu kontekstowe ===== */
function setPeerGain(userId, gain) {
    const clamped = Math.max(0, Math.min(2, gain));
    state.savedGains.set(userId, clamped);
    if (state.connected) {
        invoke?.("set_peer_gain", { senderId: userId, gain: clamped }).catch(() => { });
    }
    state.lastDetailSig = "";
    renderDetails(true);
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
        if (u.screenSharing && u.roomId === state.roomId) {
            items.push({
                label: state.watchingScreenSenderId === u.userId ? t("screenShare.stopWatching") : t("screenShare.watch"),
                action: () => {
                    if (state.watchingScreenSenderId === u.userId) {
                        window.squadScreenShare?.stopWatching();
                    } else {
                        window.squadScreenShare?.watchPeer(u.userId, u.nick);
                    }
                },
            });
        }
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
            if (u.screenSharing) {
                const liveBtn = document.createElement("button");
                liveBtn.type = "button";
                liveBtn.className = "row-live";
                liveBtn.textContent = t("screenShare.liveBadge");
                liveBtn.title = isSelf ? t("screenShare.sharingActiveTitle") : t("screenShare.watchTitle");
                liveBtn.addEventListener("click", (ev) => {
                    ev.stopPropagation();
                    if (isSelf) {
                        state.selected = { kind: "self", id: u.userId };
                        applySelectionClasses();
                        renderDetails(true);
                    } else if (u.roomId === state.roomId) {
                        window.squadScreenShare?.watchPeer(u.userId, u.nick);
                    }
                });
                badges.appendChild(liveBtn);
            }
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
        return `self:${state.nick}:${state.identityId}:${state.isAdmin}:${state.role}:${state.userGroups}:${permissions}:${state.roomId}:${state.muted}:${state.deafened}:${state.isSharingScreen}:${state.audio.pttEnabled}:${state.audio.pttVkey}:${state.audio.noiseSuppression}`;
    }
    if (sel.kind === "peer") {
        const u = getUser(sel.id);
        return `peer:${sel.id}:${state.isAdmin}:${permissions}:${u?.role}:${u?.groups}:${u?.nick}:${u?.identityId}:${u?.isAdmin}:${u?.roomId}:${u?.muted}:${u?.deafened}:${u?.screenSharing}:${state.watchingScreenSenderId}:${state.roomId}:${state.channels.length}`;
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
            hint.textContent = t("details.offlineHint");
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
        kvRow(
            grid,
            t("screenShare.previewTitle"),
            state.isSharingScreen ? t("screenShare.statusActive") : t("screenShare.statusInactive")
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
        if (state.isSharingScreen) {
            const stopShareBtn = document.createElement("button");
            stopShareBtn.type = "button";
            stopShareBtn.className = "btn btn-danger";
            stopShareBtn.textContent = t("screenShare.stop");
            stopShareBtn.addEventListener("click", () => window.squadScreenShare?.stopSharing());
            actions.appendChild(stopShareBtn);
        }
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

        if (sameRoom && u.screenSharing) {
            const streamActions = document.createElement("div");
            streamActions.className = "detail-actions";
            const isWatching = state.watchingScreenSenderId === u.userId;
            const watchBtn = document.createElement("button");
            watchBtn.type = "button";
            watchBtn.className = isWatching ? "btn btn-subtle" : "btn btn-accent";
            watchBtn.textContent = isWatching ? t("screenShare.stopWatching") : t("screenShare.watch");
            watchBtn.addEventListener("click", () => {
                if (isWatching) window.squadScreenShare?.stopWatching();
                else window.squadScreenShare?.watchPeer(u.userId, u.nick);
            });
            streamActions.appendChild(watchBtn);
            card.appendChild(streamActions);
        }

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
