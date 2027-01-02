/* ===== Administracja serwerem, grupami i kanałami ===== */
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
        els.screenShareFps.value = String(state.screenShare?.maxFps || 60);
        if (els.screenShareQuality) els.screenShareQuality.value = String(state.screenShare?.maxQuality || 90);
        els.screenShareBandwidth.value = String(state.screenShare?.maxBandwidthMbps || 25);
        els.serverNameInput.disabled = !canEdit;
        els.serverSlotsInput.disabled = !canEdit;
        for (const el of [els.screenShareEnabled, els.screenShareWidth, els.screenShareHeight, els.screenShareFps, els.screenShareQuality, els.screenShareBandwidth]) {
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
        maxFps: Math.max(1, Math.min(120, Number(els.screenShareFps?.value) || 60)),
        maxQuality: Math.max(10, Math.min(100, Number(els.screenShareQuality?.value) || 90)),
        maxBandwidthMbps: Math.max(1, Math.min(500, Number(els.screenShareBandwidth?.value) || 25)),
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
