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
            '<button id="p2p-sb-leave" type="button" data-i18n="topbar.disconnect" style="width:100%;padding:5px 8px;border:none;border-radius:6px;background:#dc2626;color:#fff;font-size:11px;font-weight:600;cursor:pointer;"></button>',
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
