(() => {
  async function applyAppVersion() {
    const targets = ["app-version-badge", "settings-app-version"]
      .map((id) => document.getElementById(id))
      .filter(Boolean);
    if (targets.length === 0) return;

    try {
      const getVersion =
        window.__TAURI__ &&
        window.__TAURI__.app &&
        window.__TAURI__.app.getVersion;
      if (typeof getVersion !== "function") return;
      const version = await getVersion();
      if (!version) return;
      const text = version.startsWith("v") ? version : `v${version}`;
      for (const el of targets) {
        el.textContent = text;
      }
    } catch (err) {
      console.error("Failed to load app version:", err);
    }
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", applyAppVersion, { once: true });
  } else {
    applyAppVersion();
  }
})();