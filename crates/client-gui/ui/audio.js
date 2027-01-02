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
        invoke("update_audio_settings", {
            settings: { ...state.audio, speechGuardStrength: state.audio?.speechGuardStrength ?? 0.75 },
        }).catch((e) => pushLocalLog("err", String(e)));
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
    const sgPct = Math.round((a.speechGuardStrength ?? 0.75) * 100);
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
                    settings: { ...state.audio, speechGuardStrength: pct / 100 },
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
