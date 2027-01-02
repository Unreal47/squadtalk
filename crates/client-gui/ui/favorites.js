/* ===== Ulubione, profil i listy znajomych ===== */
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
            fingerprint: state.connected && state.serverAddr === addr ? state.fingerprint : "",
            password: els.savePasswordChk?.checked ? (els.serverPasswordInput?.value || "").trim() : "",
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
