const THEME_KEY = "sc_theme_v2";

const THEME_PRESETS = [
    { id: "mint", name: "Mint", accent: "#14b8a6", speak: "#34d399" },
    { id: "ocean", name: "Ocean", accent: "#3b82f6", speak: "#60a5fa" },
    { id: "amber", name: "Amber", accent: "#f59e0b", speak: "#fbbf24" },
    { id: "crimson", name: "Crimson", accent: "#ef4444", speak: "#f87171" },
    { id: "violet", name: "Violet", accent: "#8b5cf6", speak: "#a78bfa" },
];

const BG_PRESETS = [
    { id: "midnight", name: "Midnight", bg: "#0f131a", elev: "#151b24", panel: "#1a212d" },
    { id: "oled", name: "OLED Black", bg: "#050608", elev: "#0c0f14", panel: "#141922" },
    { id: "charcoal", name: "Charcoal", bg: "#18181b", elev: "#202024", panel: "#27272a" },
    { id: "navy", name: "Deep Navy", bg: "#0b1120", elev: "#111827", panel: "#1e293b" },
    { id: "forest", name: "Forest", bg: "#0c1412", elev: "#121e1b", panel: "#192925" },
    { id: "light", name: "Light", bg: "#f1f5f9", elev: "#ffffff", panel: "#e2e8f0" },
    { id: "warm-light", name: "Warm Light", bg: "#f5f5f4", elev: "#fafaf9", panel: "#e7e5e4" },
];

function isLightHex(hex) {
    const clean = hex.replace("#", "");
    if (clean.length !== 6) return false;
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    return (r * 299 + g * 587 + b * 114) / 1000 > 155;
}

function shiftHex(hex, delta) {
    const clean = hex.replace("#", "");
    if (clean.length !== 6) return hex;
    const clamp = (n) => Math.max(0, Math.min(255, n));
    const r = clamp(parseInt(clean.slice(0, 2), 16) + delta);
    const g = clamp(parseInt(clean.slice(2, 4), 16) + delta);
    const b = clamp(parseInt(clean.slice(4, 6), 16) + delta);
    return `#${[r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

function loadTheme() {
    try {
        const raw = JSON.parse(localStorage.getItem(THEME_KEY) || "{}");
        return {
            preset: raw.preset || "mint",
            accent: raw.accent || "#14b8a6",
            speak: raw.speak || "#34d399",
            bgPreset: raw.bgPreset || "midnight",
            bg: raw.bg || "#0f131a",
            elev: raw.elev || "#151b24",
            panel: raw.panel || "#1a212d",
            trayIdle: raw.trayIdle || "#14b8a6",
            traySpeaking: raw.traySpeaking || "#34d399",
        };
    } catch {
        return {
            preset: "mint",
            accent: "#14b8a6",
            speak: "#34d399",
            bgPreset: "midnight",
            bg: "#0f131a",
            elev: "#151b24",
            panel: "#1a212d",
            trayIdle: "#14b8a6",
            traySpeaking: "#34d399",
        };
    }
}

let activeTheme = loadTheme();

function applyTheme(patch = {}) {
    activeTheme = { ...activeTheme, ...patch };
    const root = document.documentElement.style;
    const light = isLightHex(activeTheme.bg);

    root.setProperty("--bg", activeTheme.bg);
    root.setProperty("--bg-elev", activeTheme.elev);
    root.setProperty("--panel", activeTheme.panel);
    root.setProperty("--panel-hover", shiftHex(activeTheme.panel, light ? -12 : 10));

    root.setProperty("--text", light ? "#0f172a" : "#e5e7eb");
    root.setProperty("--text-dim", light ? "#475569" : "#94a3b8");
    root.setProperty("--border", light ? "rgba(15, 23, 42, 0.14)" : "rgba(255, 255, 255, 0.08)");
    root.setProperty("--accent", activeTheme.accent);
    root.setProperty("--speak", activeTheme.speak || activeTheme.accent);
    root.setProperty("--accent-soft", `${activeTheme.accent}26`);

    localStorage.setItem(THEME_KEY, JSON.stringify(activeTheme));

    document.querySelectorAll(".theme-swatch[data-preset]").forEach((btn) => {
        btn.classList.toggle("active", btn.dataset.preset === activeTheme.preset);
    });
    document.querySelectorAll(".theme-swatch[data-bg-preset]").forEach((btn) => {
        btn.classList.toggle("active", btn.dataset.bgPreset === activeTheme.bgPreset);
    });

    const accentPicker = document.getElementById("set-accent-picker");
    if (accentPicker && accentPicker.value.toLowerCase() !== activeTheme.accent.toLowerCase()) {
        accentPicker.value = activeTheme.accent;
    }
    const bgPicker = document.getElementById("set-bg-picker");
    if (bgPicker && bgPicker.value.toLowerCase() !== activeTheme.bg.toLowerCase()) {
        bgPicker.value = activeTheme.bg;
    }
    const trayIdlePicker = document.getElementById("set-tray-idle-picker");
    if (trayIdlePicker && trayIdlePicker.value.toLowerCase() !== activeTheme.trayIdle.toLowerCase()) {
        trayIdlePicker.value = activeTheme.trayIdle;
    }
    const traySpeakPicker = document.getElementById("set-tray-speaking-picker");
    if (traySpeakPicker && traySpeakPicker.value.toLowerCase() !== activeTheme.traySpeaking.toLowerCase()) {
        traySpeakPicker.value = activeTheme.traySpeaking;
    }

    if (window.__TAURI__?.core?.invoke) {
        window.__TAURI__.core
            .invoke("set_tray_colors", {
                idleHex: activeTheme.trayIdle,
                speakingHex: activeTheme.traySpeaking,
            })
            .catch(() => { });
    }
}

function initSettingsTabs() {
    const tabs = document.querySelectorAll("[data-settings-tab]");
    const panels = document.querySelectorAll("[data-settings-panel]");

    tabs.forEach((btn) => {
        btn.addEventListener("click", () => {
            const target = btn.dataset.settingsTab;
            tabs.forEach((b) => b.classList.toggle("active", b.dataset.settingsTab === target));
            panels.forEach((p) =>
                p.classList.toggle("hidden", p.dataset.settingsPanel !== target)
            );
        });
    });
}

function initThemeAndLanguage() {
    const presetBox = document.getElementById("theme-presets");
    const bgPresetBox = document.getElementById("bg-presets");
    const accentPicker = document.getElementById("set-accent-picker");
    const bgPicker = document.getElementById("set-bg-picker");
    const trayIdlePicker = document.getElementById("set-tray-idle-picker");
    const traySpeakPicker = document.getElementById("set-tray-speaking-picker");
    const langSelect = document.getElementById("set-lang-select");

    if (presetBox) {
        presetBox.innerHTML = "";
        for (const p of THEME_PRESETS) {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "theme-swatch";
            btn.dataset.preset = p.id;
            btn.innerHTML = `<span class="swatch-dot" style="background:${p.accent}"></span><span>${p.name}</span>`;
            btn.addEventListener("click", () => {
                applyTheme({ preset: p.id, accent: p.accent, speak: p.speak });
            });
            presetBox.appendChild(btn);
        }
    }

    if (bgPresetBox) {
        bgPresetBox.innerHTML = "";
        for (const b of BG_PRESETS) {
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "theme-swatch";
            btn.dataset.bgPreset = b.id;
            btn.innerHTML = `<span class="swatch-dot" style="background:${b.bg};border:1px solid rgba(255,255,255,0.25)"></span><span>${b.name}</span>`;
            btn.addEventListener("click", () => {
                applyTheme({ bgPreset: b.id, bg: b.bg, elev: b.elev, panel: b.panel });
            });
            bgPresetBox.appendChild(btn);
        }
    }

    if (accentPicker) {
        accentPicker.addEventListener("input", () => {
            applyTheme({ preset: "custom", accent: accentPicker.value, speak: accentPicker.value });
        });
    }

    if (bgPicker) {
        bgPicker.addEventListener("input", () => {
            const bg = bgPicker.value;
            const step = isLightHex(bg) ? -10 : 8;
            applyTheme({
                bgPreset: "custom",
                bg,
                elev: shiftHex(bg, step),
                panel: shiftHex(bg, step * 2),
            });
        });
    }

    if (trayIdlePicker) {
        trayIdlePicker.addEventListener("input", () => {
            applyTheme({ trayIdle: trayIdlePicker.value });
        });
    }

    if (traySpeakPicker) {
        traySpeakPicker.addEventListener("input", () => {
            applyTheme({ traySpeaking: traySpeakPicker.value });
        });
    }

    applyTheme();
    initSettingsTabs();

    if (langSelect && window.SquadI18n) {
        langSelect.innerHTML = "";
        for (const l of window.SquadI18n.AVAILABLE_LANGS) {
            const opt = document.createElement("option");
            opt.value = l.code;
            opt.textContent = l.name;
            langSelect.appendChild(opt);
        }
        window.SquadI18n.initI18n().then(() => {
            langSelect.value = window.SquadI18n.getLang();
        });
        langSelect.addEventListener("change", () => {
            window.SquadI18n.setLanguage(langSelect.value);
        });
    }
}

document.addEventListener("DOMContentLoaded", initThemeAndLanguage);