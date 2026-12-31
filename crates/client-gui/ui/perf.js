// Optional client/server performance panel. Nothing is polled while it is hidden.
(function initPerfPanel() {
    const STORAGE_KEY = "sc_perf_panel";
    const POLL_MS = 2000;
    const button = document.getElementById("perf-btn");
    const panel = document.getElementById("perf-panel");
    const body = document.getElementById("perf-body");
    let timer = null;
    let usage = null;
    let link;
    let server;

    // Turns growing counters into per-second values between two distinct samples.
    function tracker(stale) {
        let previous = null;
        let rates = null;
        const skip = stale?.uptimeMs;
        return (sample, keys) => {
            if (!sample || sample.uptimeMs === skip) return null;
            if (previous && sample.uptimeMs > previous.uptimeMs) {
                const seconds = (sample.uptimeMs - previous.uptimeMs) / 1000;
                rates = Object.fromEntries(keys.map((key) => [key, Math.max(0, sample[key] - previous[key]) / seconds]));
            } else if (previous && sample.uptimeMs < previous.uptimeMs) {
                rates = null;
            }
            previous = sample;
            return { ...sample, rates };
        };
    }

    const number = (value, digits = 0) => value.toFixed(digits);
    const percent = (value) => value == null ? "—" : `${number(value, 1)}%`;
    const memory = (bytes) => bytes ? `${number(bytes / 1048576)} MB` : "—";
    const traffic = (bytes, packets) => bytes == null ? "—"
        : t("perf.rate", { kbps: number(bytes * 8 / 1000), pps: number(packets) });
    const duration = (ms) => {
        const total = Math.floor(ms / 1000);
        const pad = (value) => String(value).padStart(2, "0");
        return `${Math.floor(total / 3600)}:${pad(Math.floor(total / 60) % 60)}:${pad(total % 60)}`;
    };

    function section(title, rows, note) {
        const heading = document.createElement("h4");
        heading.textContent = title;
        body.appendChild(heading);
        if (note) {
            const hint = document.createElement("p");
            hint.textContent = note;
            body.appendChild(hint);
        }
        for (const [label, value] of rows) {
            const row = document.createElement("div");
            row.className = "perf-row";
            const name = document.createElement("span");
            name.textContent = label;
            const data = document.createElement("strong");
            data.textContent = value;
            row.append(name, data);
            body.appendChild(row);
        }
    }

    function render() {
        const connected = state.connected;
        const own = connected ? link(state.linkStats, ["txBytes", "rxBytes", "txPackets", "rxPackets"]) : null;
        body.textContent = "";
        section(t("perf.client"), [
            [t("perf.cpu"), percent(usage?.cpuPct)],
            [t("perf.memory"), memory(usage?.memoryBytes)],
            [t("perf.ping"), connected ? `${state.rttMs} ms` : "—"],
            [t("perf.voiceLoss"), connected ? percent(state.packetLossPct) : "—"],
            [t("perf.upload"), traffic(own?.rates?.txBytes, own?.rates?.txPackets)],
            [t("perf.download"), traffic(own?.rates?.rxBytes, own?.rates?.rxPackets)],
            [t("perf.lostPackets"), own ? String(own.lostPackets) : "—"],
        ]);

        let note = null;
        let stats = null;
        if (!connected) note = t("perf.notConnected");
        else if (state.linkStats && !state.serverStatsSupported) note = t("perf.oldServer");
        else if (!canViewServer()) note = t("perf.noPermission");
        else {
            stats = server(state.serverStats,
                ["voiceInBytes", "voiceInPackets", "voiceOutBytes", "voiceOutPackets"]);
            if (!stats) note = t("perf.waiting");
        }
        section(t("perf.server"), stats ? [
            [t("perf.cpu"), percent(stats.cpuPct)],
            [t("perf.memory"), memory(stats.memoryBytes)],
            [t("perf.uptime"), duration(stats.uptimeMs)],
            [t("perf.usersChannels"), `${stats.clients} / ${stats.channels}`],
            [t("perf.voiceIn"), traffic(stats.rates?.voiceInBytes, stats.rates?.voiceInPackets)],
            [t("perf.voiceOut"), traffic(stats.rates?.voiceOutBytes, stats.rates?.voiceOutPackets)],
            [t("perf.rateLimited"), String(stats.voiceRateLimited)],
            [t("perf.sendErrors"), String(stats.voiceSendErrors)],
            [t("perf.clientRtt"), `${stats.avgRttMs} / ${stats.maxRttMs} ms`],
        ] : [], note);
    }

    function canViewServer() {
        return state.role === "owner" || state.role === "administrator";
    }

    async function poll() {
        try {
            usage = await invoke("request_performance", {
                includeServer: state.connected && canViewServer(),
            });
        } catch (err) {
            pushLocalLog("err", String(err));
        }
        if (timer) render();
    }

    function setOpen(open) {
        clearInterval(timer);
        timer = null;
        panel.classList.toggle("hidden", !open);
        button.setAttribute("aria-pressed", String(open));
        localStorage.setItem(STORAGE_KEY, open ? "1" : "0");
        if (!open || !invoke) return;
        usage = null;
        link = tracker(state.linkStats);
        server = tracker(state.serverStats);
        timer = setInterval(poll, POLL_MS);
        render();
        poll();
    }

    button.addEventListener("click", () => setOpen(panel.classList.contains("hidden")));
    document.getElementById("perf-close-btn").addEventListener("click", () => setOpen(false));
    setOpen(localStorage.getItem(STORAGE_KEY) === "1");
})();
