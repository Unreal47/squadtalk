// === SquadTalk auto-update (Tauri invoke) ===
async function checkSquadTalkUpdate() {
  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  if (!invoke) {
    throw new Error(t("update.noTauri"));
  }
  const info = await invoke("check_update");
  console.log("Update info:", info);
  return info;
}

async function applySquadTalkUpdate() {
  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  if (!invoke) {
    throw new Error(t("update.noTauri"));
  }
  return await invoke("apply_update");
}

function tUpdate(key, fallback, vars = {}) {
  if (window.SquadI18n?.t) {
    const translated = window.SquadI18n.t(key, vars);
    if (typeof translated === "string" && translated !== key) {
      return translated;
    }
  }
  return Object.entries(vars).reduce((s, [k, v]) => s.replaceAll(`{${k}}`, String(v)), fallback);
}

function setUpdateStatus(text, isError = false) {
  const el = document.querySelector("#update-status, [data-update-status]");
  if (el) {
    el.textContent = text;
    el.dataset.error = isError ? "1" : "0";
  }
  console[isError ? "error" : "log"]("[update]", text);
}

function isReleaseNotFoundError(err) {
  const msg = String(err?.message ?? err ?? "");
  return msg.includes("404") || /not found/i.test(msg);
}

async function onCheckUpdateClick(btn) {
  if (btn) btn.disabled = true;
  setUpdateStatus(tUpdate("update.checking", "Checking for updates…"));
  try {
    const info = await checkSquadTalkUpdate();
    const applyBtn = document.querySelector("#apply-update-btn, [data-action='apply-update']");
    if (info && (info.has_update ?? info.available)) {
      const ver = info.latest_tag ?? info.latest_version ?? info.version ?? tUpdate("update.newVersion", "new version");
      setUpdateStatus(tUpdate("update.available", "Update available: {version}", { version: ver }));
      if (applyBtn) applyBtn.disabled = false;
    } else {
      setUpdateStatus(tUpdate("update.upToDate", "SquadTalk is up to date."));
    }
  } catch (err) {
    if (isReleaseNotFoundError(err)) {
      setUpdateStatus(
        tUpdate("update.notFound", "No published release found (404)."),
        true
      );
    } else {
      const msg = err?.message ?? String(err);
      setUpdateStatus(tUpdate("update.checkFailed", "Could not check for updates: {error}", { error: msg }), true);
    }
  } finally {
    if (btn) btn.disabled = false;
  }
}

async function onApplyUpdateClick(btn) {
  if (btn) btn.disabled = true;
  setUpdateStatus(tUpdate("update.applying", "Downloading and installing update…"));
  try {
    await applySquadTalkUpdate();
    setUpdateStatus(tUpdate("update.started", "Update started. SquadTalk will restart to finish installing."));
  } catch (err) {
    if (isReleaseNotFoundError(err)) {
      setUpdateStatus(tUpdate("update.downloadNotFound", "Could not download the release package (404)."), true);
    } else {
      const msg = err?.message ?? String(err);
      setUpdateStatus(tUpdate("update.applyFailed", "Update failed: {error}", { error: msg }), true);
    }
    if (btn) btn.disabled = false;
  }
}

document.addEventListener("click", (ev) => {
  const checkBtn = ev.target.closest("#check-update-btn, [data-action='check-update']");
  if (checkBtn) {
    ev.preventDefault();
    onCheckUpdateClick(checkBtn);
    return;
  }
  const applyBtn = ev.target.closest("#apply-update-btn, [data-action='apply-update']");
  if (applyBtn) {
    ev.preventDefault();
    onApplyUpdateClick(applyBtn);
  }
});

// === BUY COFFEE EXTERNAL OPEN ===
document.addEventListener("click", async (e) => {
  const link = e.target.closest("#buy-coffee-btn, [data-external-url]");
  if (!link) return;
  e.preventDefault();
  const url = link.getAttribute("href") || link.dataset.externalUrl;
  if (!url || !/^https?:\/\//i.test(url)) return;

  const invoke = window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  if (typeof invoke === "function") {
    try {
      await invoke("open_external_url", { url });
      return;
    } catch (err) {
      console.warn("[buy-coffee] invoke open_external_url failed:", err);
    }
  }
  window.open(url, "_blank", "noopener,noreferrer");
});

// === Auto-check update on startup (custom modal) ===
function showUpdateModal(latestTag, currentVersion) {
  if (document.getElementById("st-update-modal")) return;

  const overlay = document.createElement("div");
  overlay.id = "st-update-modal";
  overlay.className = "st-update-overlay";

  const curText = currentVersion ? `v${String(currentVersion).replace(/^v/, "")}` : "—";
  const verText = latestTag || t("update.newVersion");

  const dialog = document.createElement("div");
  dialog.className = "st-update-dialog";
  dialog.setAttribute("role", "dialog");
  dialog.setAttribute("aria-modal", "true");
  dialog.setAttribute("aria-labelledby", "st-update-title");

  const header = document.createElement("div");
  header.className = "st-update-header";
  const badgeEl = document.createElement("span");
  badgeEl.className = "st-update-badge";
  badgeEl.textContent = t("update.modalBadge");
  const titleEl = document.createElement("h3");
  titleEl.id = "st-update-title";
  titleEl.textContent = `SquadTalk ${verText}`;
  header.append(badgeEl, titleEl);

  const promptEl = document.createElement("p");
  promptEl.className = "st-update-text";
  promptEl.textContent = t("update.modalPrompt", { latest: verText, current: curText });

  const statusEl = document.createElement("p");
  statusEl.className = "st-update-status";
  statusEl.id = "st-update-status";

  const actions = document.createElement("div");
  actions.className = "st-update-actions";
  const laterBtn = document.createElement("button");
  laterBtn.type = "button";
  laterBtn.className = "st-btn st-btn-secondary";
  laterBtn.id = "st-update-later";
  laterBtn.textContent = t("update.laterBtn");

  const nowBtn = document.createElement("button");
  nowBtn.type = "button";
  nowBtn.className = "st-btn st-btn-primary";
  nowBtn.id = "st-update-now";
  nowBtn.textContent = t("update.nowBtn");

  actions.append(laterBtn, nowBtn);
  dialog.append(header, promptEl, statusEl, actions);
  overlay.appendChild(dialog);
  document.body.appendChild(overlay);

  const close = () => {
    document.removeEventListener("keydown", onKeyDown);
    overlay.remove();
  };
  const onKeyDown = (e) => {
    if (e.key === "Escape") close();
  };

  document.addEventListener("keydown", onKeyDown);
  overlay.addEventListener("click", (e) => {
    if (e.target === overlay) close();
  });

  laterBtn.addEventListener("click", close);
  nowBtn.addEventListener("click", async () => {
    nowBtn.disabled = true;
    laterBtn.disabled = true;
    nowBtn.textContent = t("update.updatingBtn");
    statusEl.textContent = t("update.verifying");
    try {
      await applySquadTalkUpdate();
    } catch (err) {
      statusEl.textContent = t("update.applyFailed", { error: String(err) });
      nowBtn.disabled = false;
      laterBtn.disabled = false;
      nowBtn.textContent = t("update.retryBtn");
    }
  });
}

function showUpdateBanner(info) {
  if (!info || !(info.has_update ?? info.available)) return;
  if (document.getElementById("st-update-banner")) return;

  const ver = info.latest_tag ?? info.latest_version ?? info.version ?? t("update.newVersion");
  const rawCur = info.current_version ?? "";
  const cur = rawCur ? `v${String(rawCur).replace(/^v/, "")}` : "";
  const bar = document.createElement("div");
  bar.id = "st-update-banner";
  bar.style.cssText = "position:fixed;left:16px;bottom:16px;z-index:9999;display:flex;align-items:center;gap:10px;background:#0f172a;color:#f8fafc;border:1px solid #38bdf8;padding:10px 14px;border-radius:8px;box-shadow:0 8px 24px rgba(0,0,0,0.4);font-size:13px;";

  const txt = document.createElement("span");
  const btn = document.createElement("button");
  btn.type = "button";
  btn.style.cssText = "background:#0284c7;color:#fff;border:0;padding:5px 10px;border-radius:6px;cursor:pointer;font-weight:600;";

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.textContent = "×";
  closeBtn.style.cssText = "background:transparent;color:#94a3b8;border:0;font-size:16px;cursor:pointer;padding:0 4px;";

  const syncBannerText = () => {
    txt.textContent = cur
      ? t("update.bannerText", { latest: ver, current: cur })
      : t("update.bannerTextNoCur", { latest: ver });
    btn.textContent = t("update.bannerBtn");
    closeBtn.title = t("btn.close");
    closeBtn.setAttribute("aria-label", t("btn.close"));
  };
  syncBannerText();

  const cleanup = () => {
    window.removeEventListener("squad:lang-changed", syncBannerText);
    bar.remove();
  };

  window.addEventListener("squad:lang-changed", syncBannerText);
  btn.onclick = () => {
    cleanup();
    showUpdateModal(ver, rawCur);
  };
  closeBtn.onclick = cleanup;

  bar.append(txt, btn, closeBtn);
  document.body.appendChild(bar);
}

async function autoCheckUpdateOnStartup() {
  try {
    const info = await checkSquadTalkUpdate();
    if (info && (info.has_update ?? info.available)) {
      showUpdateBanner(info);
    }
  } catch (err) {
    console.warn("[auto-update] Startup check failed:", err);
  }
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", () => setTimeout(autoCheckUpdateOnStartup, 2000));
} else {
  setTimeout(autoCheckUpdateOnStartup, 2000);
}
