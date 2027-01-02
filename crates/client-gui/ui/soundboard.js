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
                    monitor: Boolean(sb.monitor),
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
