let timer = null;

self.onmessage = (event) => {
    const data = event.data || {};
    if (data.type === "start") {
        if (timer) clearInterval(timer);
        const intervalMs = Math.max(8, Number(data.intervalMs) || 33);
        timer = setInterval(() => {
            self.postMessage("tick");
        }, intervalMs);
    } else if (data.type === "stop") {
        if (timer) {
            clearInterval(timer);
            timer = null;
        }
    }
};
