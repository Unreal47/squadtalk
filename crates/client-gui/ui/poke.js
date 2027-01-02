// === SquadTalk Poke notifications ===
(function initSquadTalkPoke() {
  const getInvoke = () => window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke;
  const getListen = () => window.__TAURI__?.event?.listen;

  function showPokeToast(fromNick, message) {
    let container = document.getElementById("st-poke-toast-container");
    if (!container) {
      container = document.createElement("div");
      container.id = "st-poke-toast-container";
      container.style.cssText = "position:fixed;top:18px;right:18px;z-index:10050;display:flex;flex-direction:column;gap:8px;pointer-events:none;";
      document.body.appendChild(container);
    }
    const toast = document.createElement("div");
    toast.style.cssText = "background:#1e293b;color:#f8fafc;border:1px solid #f59e0b;border-left:4px solid #f59e0b;padding:12px 16px;border-radius:8px;box-shadow:0 10px 25px rgba(0,0,0,0.45);min-width:240px;max-width:340px;font-family:inherit;pointer-events:auto;";
    const title = document.createElement("div");
    title.style.cssText = "font-weight:700;font-size:13px;color:#fbbf24;margin-bottom:4px;";
    title.textContent = fromNick || t("poke.errorTitle");
    const body = document.createElement("div");
    body.style.cssText = "font-size:13px;opacity:0.95;word-break:break-word;";
    body.textContent = message || t("poke.defaultMsg");
    toast.appendChild(title);
    toast.appendChild(body);
    toast.onclick = () => toast.remove();
    container.appendChild(toast);
    setTimeout(() => { if (toast.parentNode) toast.remove(); }, 6000);
  }

  window.pokeUser = async function pokeUser(targetUserId, nick) {
    const invoke = getInvoke();
    if (!invoke) return;
    const targetName = nick || t("poke.fallbackUser", { id: targetUserId });
    const msg = window.prompt(t("poke.prompt", { nick: targetName }), t("poke.defaultPromptMsg"));
    if (msg === null) return;
    const trimmed = msg.trim();
    try {
      await invoke("poke_user", { targetUserId: Number(targetUserId), message: trimmed });
      appendPokeEventToUi(
        trimmed
          ? t("poke.eventOutMsg", { nick: targetName, msg: trimmed })
          : t("poke.eventOut", { nick: targetName }),
        "out"
      );
    } catch (err) {
      console.error("[poke] send failed:", err);
      appendPokeEventToUi(t("poke.eventErr", { nick: targetName, err: String(err) }), "err");
      showPokeToast(t("poke.errorTitle"), String(err));
    }
  };

  function bindListener() {
    const listen = getListen();
    if (!listen) {
      setTimeout(bindListener, 500);
      return;
    }
    listen("squadtalk://poked", (event) => {
      const p = event?.payload || {};
      const invoke = getInvoke();
      if (invoke) {
        invoke("play_sfx", { kind: "poke" }).catch((e) => console.warn("[poke] sfx err:", e));
      }
      showPokeModal(p);
    }).catch((e) => console.error("[poke] listen err:", e));
  }

  bindListener();
})();

function appendPokeEventToUi(text, kind = "poke") {
  const timeStr = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const tone = kind === "err" ? "error" : kind === "out" ? "info" : "ok";

  if (typeof state !== "undefined" && Array.isArray(state.logs)) {
    state.lastLogSeq = (Number(state.lastLogSeq) || 0) + 1;
    state.logs.push({
      seq: state.lastLogSeq,
      time: timeStr,
      text,
      kind: tone,
      scope: "events",
    });
    if (state.logs.length > 500) state.logs.shift();
    if (state.activeTab === "events" && typeof renderBottom === "function") {
      renderBottom();
    }
    return;
  }

  console.log(`[poke-event ${timeStr}]`, text);
}

function showPokeModal(payload) {
  const existing = document.getElementById("st-poke-modal");
  if (existing) existing.remove();

  const fromId = payload?.from_user_id ?? payload?.fromUserId;
  const fromNick = payload?.from_nick || payload?.fromNick || t("poke.fallbackUser", { id: fromId ?? "?" });
  const msg = (payload?.message || "").trim();

  appendPokeEventToUi(
    msg ? t("poke.eventInMsg", { nick: fromNick, msg }) : t("poke.eventIn", { nick: fromNick }),
    "poke"
  );

  const resolveInvoke = () => {
    return window.__TAURI__?.core?.invoke || window.__TAURI__?.invoke || window.__TAURI_INTERNALS__?.invoke || null;
  };

  const backdrop = document.createElement("div");
  backdrop.id = "st-poke-modal";
  backdrop.style.cssText =
    "position:fixed;inset:0;z-index:10000;display:flex;align-items:center;justify-content:center;background:rgba(2,6,23,0.65);backdrop-filter:blur(2px);";

  const card = document.createElement("div");
  card.style.cssText =
    "min-width:320px;max-width:460px;width:90%;background:#0f172a;color:#f8fafc;border:1px solid #38bdf8;border-radius:12px;padding:20px;box-shadow:0 20px 50px rgba(0,0,0,0.6);display:flex;flex-direction:column;gap:12px;";

  const title = document.createElement("div");
  title.textContent = t("poke.modalTitle", { nick: fromNick });
  title.style.cssText = "font-size:18px;font-weight:700;color:#e0f2fe;";

  const body = document.createElement("div");
  body.textContent = msg || t("poke.modalDefaultBody");
  body.style.cssText = "font-size:14px;line-height:1.45;color:#cbd5e1;word-break:break-word;";

  const statusEl = document.createElement("div");
  statusEl.style.cssText = "font-size:12px;color:#f87171;min-height:16px;display:none;";

  const actions = document.createElement("div");
  actions.style.cssText = "display:flex;justify-content:flex-end;gap:8px;margin-top:6px;";

  const closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.textContent = t("btn.close");
  closeBtn.style.cssText =
    "background:#1e293b;color:#f8fafc;border:1px solid #475569;padding:7px 14px;border-radius:8px;cursor:pointer;font-weight:600;";
  closeBtn.onclick = () => backdrop.remove();

  const hasValidId = fromId !== undefined && fromId !== null && Number.isFinite(Number(fromId));
  let replyInput = null;
  let replyBtn = null;

  const sendReply = async () => {
    if (!hasValidId || !replyBtn) return;
    const inv = resolveInvoke();
    if (!inv) {
      statusEl.textContent = t("poke.errNoTauri");
      statusEl.style.display = "block";
      return;
    }
    const text = (replyInput?.value || "").trim() || t("poke.defaultReply");
    replyBtn.disabled = true;
    if (replyInput) replyInput.disabled = true;
    statusEl.style.display = "none";
    try {
      await inv("poke_user", { targetUserId: Number(fromId), message: text });
      appendPokeEventToUi(t("poke.eventReply", { nick: fromNick, msg: text }), "out");
      backdrop.remove();
    } catch (err) {
      console.error("[poke] reply failed:", err);
      appendPokeEventToUi(t("poke.eventErr", { nick: fromNick, err: String(err) }), "err");
      statusEl.textContent = t("poke.sendErr", { err: String(err) });
      statusEl.style.display = "block";
      replyBtn.disabled = false;
      if (replyInput) replyInput.disabled = false;
    }
  };

  if (hasValidId) {
    replyInput = document.createElement("input");
    replyInput.type = "text";
    replyInput.placeholder = t("poke.replyPlaceholder");
    replyInput.maxLength = 200;
    replyInput.style.cssText =
      "width:100%;box-sizing:border-box;background:#020617;color:#f8fafc;border:1px solid #334155;border-radius:8px;padding:9px 12px;font-size:13px;outline:none;";
    replyInput.onkeydown = (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        sendReply();
      }
    };

    replyBtn = document.createElement("button");
    replyBtn.type = "button";
    replyBtn.textContent = t("poke.replyBtn");
    replyBtn.style.cssText =
      "background:#0284c7;color:#fff;border:0;padding:7px 14px;border-radius:8px;cursor:pointer;font-weight:600;";
    replyBtn.onclick = sendReply;

    actions.append(replyBtn);
  }

  actions.append(closeBtn);
  card.append(title, body);
  if (replyInput) card.append(replyInput);
  card.append(statusEl, actions);
  backdrop.append(card);
  document.body.append(backdrop);
  if (replyInput) replyInput.focus();
}
