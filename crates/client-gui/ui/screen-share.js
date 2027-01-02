// === Screen sharing ===
(function initScreenShare() {
  const getInvoke = () => window.__TAURI__?.core?.invoke ?? window.__TAURI__?.invoke ?? window.__TAURI_INTERNALS__?.invoke ?? null;
  const getListen = () => window.__TAURI__?.event?.listen;
  const button = document.getElementById("screen-share-btn");
  const buttonLabel = button?.querySelector("span");
  const shareModal = document.getElementById("screen-share-modal");
  const shareForm = document.getElementById("screen-share-form");
  const limitsInfo = document.getElementById("screen-share-limits-info");
  const resSelect = document.getElementById("share-res-select");
  const fpsSelect = document.getElementById("share-fps-select");
  const audioModeSelect = document.getElementById("share-audio-mode");
  const audioAppRow = document.getElementById("share-audio-app-row");
  const audioAppSelect = document.getElementById("share-audio-app");
  const audioRefreshBtn = document.getElementById("share-audio-refresh");

  const overlay = document.getElementById("screen-share-overlay");
  const canvasEl = document.getElementById("screen-share-canvas");
  const canvasCtx = canvasEl?.getContext("2d", { alpha: false });
  const title = document.getElementById("screen-share-title");
  const metaEl = document.getElementById("screen-share-meta");
  const volumeInput = document.getElementById("screen-share-volume");
  const volumeVal = document.getElementById("screen-share-volume-val");
  const closeButton = document.getElementById("screen-share-close");
  const fullscreenButton = document.getElementById("screen-share-fullscreen");

  let stream = null;
  let video = null;
  let captureCanvas = null;
  let captureCtx = null;
  let worker = null;
  let fallbackTimer = null;
  let shareId = null;
  let sequence = 0;
  let sendingFrame = false;
  let dynamicQuality = 0.78;

  const activeShares = new Map();
  const dismissedSenders = new Set();
  let watchingShare = null;
  let framePullRunning = false;
  let framePullQueued = false;
  let rxFpsCount = 0;
  let rxFpsWindowStart = performance.now();
  let rxLastFps = 0;

  function updateShareButtonUi() {
    const sharing = shareId !== null;
    state.isSharingScreen = sharing;
    if (button) {
      button.classList.toggle("active", sharing);
      button.setAttribute("aria-pressed", String(sharing));
    }
    if (buttonLabel) {
      buttonLabel.textContent = sharing ? t("screenShare.stopShort") : t("screenShare.button");
    }
  }

  function updateAudioAppVisibility() {
    if (!audioAppRow || !audioModeSelect) return;
    audioAppRow.classList.toggle("hidden", audioModeSelect.value !== "app");
  }

  async function refreshAudioSources() {
    const inv = getInvoke();
    if (!inv || !audioAppSelect) return;
    const prevVal = audioAppSelect.value;
    try {
      const list = await inv("list_screen_audio_sources");
      audioAppSelect.innerHTML = "";
      if (!Array.isArray(list) || list.length === 0) {
        const opt = document.createElement("option");
        opt.value = "";
        opt.textContent = t("screenShare.noAppsFound");
        audioAppSelect.appendChild(opt);
        return;
      }
      for (const item of list) {
        const opt = document.createElement("option");
        opt.value = String(item.pid);
        const audioIcon = item.hasAudio ? "🔊 " : "";
        opt.textContent = `${audioIcon}${item.title} (${item.exeName})`;
        audioAppSelect.appendChild(opt);
      }
      if (prevVal && [...audioAppSelect.options].some((o) => o.value === prevVal)) {
        audioAppSelect.value = prevVal;
      }
    } catch (err) {
      console.error("[screen-share] list_screen_audio_sources failed:", err);
    }
  }

  async function openShareModal() {
    if (!state.connected) {
      alert(t("screenShare.connectFirst"));
      return;
    }
    if (state.screenShare?.enabled === false) {
      alert(t("screenShare.disabledByServer"));
      return;
    }
    const maxW = state.screenShare?.maxWidth || 1920;
    const maxH = state.screenShare?.maxHeight || 1080;
    const maxFps = state.screenShare?.maxFps || 60;
    const maxQ = state.screenShare?.maxQuality || 90;
    const maxBw = state.screenShare?.maxBandwidthMbps || 25;
    if (limitsInfo) {
      limitsInfo.textContent = t("screenShare.serverLimits", {
        width: maxW,
        height: maxH,
        fps: maxFps,
        quality: maxQ,
        bandwidth: maxBw,
      });
    }
    updateAudioAppVisibility();
    await refreshAudioSources();
    shareModal?.classList.remove("hidden");
  }

  function stopCaptureLoop() {
    if (worker) {
      worker.postMessage({ type: "stop" });
      worker.terminate();
      worker = null;
    }
    if (fallbackTimer) {
      clearInterval(fallbackTimer);
      fallbackTimer = null;
    }
    sendingFrame = false;
  }

  function stopSharing() {
    stopCaptureLoop();
    if (video) {
      video.pause();
      video.srcObject = null;
      video = null;
    }
    captureCanvas = null;
    captureCtx = null;
    if (stream) {
      stream.getTracks().forEach((track) => track.stop());
      stream = null;
    }
    if (shareId !== null) {
      const endedId = shareId;
      shareId = null;
      getInvoke()?.("stop_screen_share", { shareId: endedId }).catch(console.error);
    }
    updateShareButtonUi();
    renderDetails(true);
  }

  function encodeBlob(canvas, quality) {
    if (typeof canvas.convertToBlob === "function") {
      return canvas.convertToBlob({ type: "image/jpeg", quality });
    }
    return new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", quality));
  }

  async function startSharingWithOptions(opts) {
    const inv = getInvoke();
    if (!state.connected) {
      alert(t("screenShare.connectFirst"));
      return;
    }
    if (state.screenShare?.enabled === false) {
      alert(t("screenShare.disabledByServer"));
      return;
    }
    if (!inv) {
      alert(t("screenShare.desktopOnly"));
      return;
    }
    if (!navigator.mediaDevices?.getDisplayMedia) {
      alert(t("screenShare.unsupported"));
      return;
    }

    const srvMaxW = state.screenShare?.maxWidth || 1920;
    const srvMaxH = state.screenShare?.maxHeight || 1080;
    const srvMaxFps = state.screenShare?.maxFps || 60;
    const srvMaxQuality = Math.min(0.95, Math.max(0.15, (state.screenShare?.maxQuality || 90) / 100));
    const srvMaxBwMbps = state.screenShare?.maxBandwidthMbps || 25;

    const reqW = opts.res === "720" ? Math.min(1280, srvMaxW) : opts.res === "1080" ? Math.min(1920, srvMaxW) : srvMaxW;
    const reqH = opts.res === "720" ? Math.min(720, srvMaxH) : opts.res === "1080" ? Math.min(1080, srvMaxH) : srvMaxH;
    const targetFps = Math.max(1, Math.min(srvMaxFps, opts.fps || srvMaxFps));

    try {
      // Never capture browser/mic audio via getDisplayMedia; native WASAPI process loopback handles app audio cleanly.
      stream = await navigator.mediaDevices.getDisplayMedia({
        video: {
          width: { ideal: reqW, max: srvMaxW },
          height: { ideal: reqH, max: srvMaxH },
          frameRate: { ideal: targetFps, max: srvMaxFps },
        },
        audio: false,
      });
      const videoTrack = stream.getVideoTracks()[0];
      if (!videoTrack) throw new Error(t("screenShare.noVideo"));

      shareId = (Date.now() & 0x7fffffff) * 1000 + Math.floor(Math.random() * 1000);
      sequence = 0;
      dynamicQuality = Math.min(srvMaxQuality, 0.82);

      await inv("start_screen_share", {
        shareId,
        audioMode: opts.audioMode,
        targetPid: opts.targetPid,
      });

      video = document.createElement("video");
      video.srcObject = stream;
      video.muted = true;
      video.playsInline = true;
      await video.play();

      const budgetBytesPerFrame = Math.max(12_000, Math.floor((srvMaxBwMbps * 125_000) / targetFps));
      const pumpFrame = async () => {
        if (sendingFrame || !video || video.readyState < 2 || shareId === null) return;
        sendingFrame = true;
        try {
          const settings = videoTrack.getSettings();
          const sourceW = video.videoWidth || settings.width || reqW;
          const sourceH = video.videoHeight || settings.height || reqH;
          const maxW = Math.min(reqW, state.screenShare?.maxWidth || srvMaxW);
          const maxH = Math.min(reqH, state.screenShare?.maxHeight || srvMaxH);
          const scale = Math.min(1, maxW / sourceW, maxH / sourceH);
          const width = Math.max(320, Math.round(sourceW * scale));
          const height = Math.max(180, Math.round(sourceH * scale));

          if (!captureCanvas || captureCanvas.width !== width || captureCanvas.height !== height) {
            if (typeof OffscreenCanvas === "function") {
              captureCanvas = new OffscreenCanvas(width, height);
            } else {
              captureCanvas = document.createElement("canvas");
              captureCanvas.width = width;
              captureCanvas.height = height;
            }
            captureCtx = captureCanvas.getContext("2d", { alpha: false });
          }

          captureCtx.drawImage(video, 0, 0, width, height);
          const maxQ = Math.min(0.95, Math.max(0.15, (state.screenShare?.maxQuality || 90) / 100));
          const blob = await encodeBlob(captureCanvas, Math.min(dynamicQuality, maxQ));
          if (!blob || shareId === null) return;

          if (blob.size > budgetBytesPerFrame) {
            dynamicQuality = Math.max(0.35, dynamicQuality - 0.06);
          } else if (blob.size < budgetBytesPerFrame * 0.72) {
            dynamicQuality = Math.min(maxQ, dynamicQuality + 0.03);
          }

          if (blob.size > 3_900_000) return;
          const raw = new Uint8Array(await blob.arrayBuffer());
          const packet = new Uint8Array(17 + raw.length);
          const view = new DataView(packet.buffer);
          view.setBigUint64(0, BigInt(shareId), false);
          view.setUint32(8, sequence++, false);
          view.setUint16(12, width, false);
          view.setUint16(14, height, false);
          packet[16] = 1; // JPEG
          packet.set(raw, 17);

          await inv("send_screen_frame_bin", packet).catch(() => {});
        } finally {
          sendingFrame = false;
        }
      };

      const intervalMs = Math.max(8, Math.round(1000 / targetFps));
      try {
        worker = new Worker("screen-worker.js");
        worker.onmessage = () => {
          pumpFrame();
        };
        worker.postMessage({ type: "start", intervalMs });
      } catch {
        fallbackTimer = setInterval(pumpFrame, intervalMs);
      }

      videoTrack.onended = stopSharing;
      updateShareButtonUi();
      renderDetails(true);
    } catch (err) {
      stopSharing();
      console.error("[screen-share] start failed:", err);
      alert(t("screenShare.startFailed", { error: err?.message || err }));
    }
  }

  function updateFullscreenLabel() {
    if (!fullscreenButton) return;
    const isFs = document.fullscreenElement === overlay;
    fullscreenButton.textContent = isFs ? t("screenShare.exitFullscreen") : t("screenShare.fullscreen");
  }

  async function toggleFullscreen() {
    if (!overlay) return;
    try {
      if (document.fullscreenElement === overlay) {
        await document.exitFullscreen?.();
      } else if (overlay.requestFullscreen) {
        await overlay.requestFullscreen();
      } else if (overlay.webkitRequestFullscreen) {
        overlay.webkitRequestFullscreen();
      }
    } catch (err) {
      console.error("[screen-share] fullscreen failed:", err);
    } finally {
      updateFullscreenLabel();
    }
  }

  function clearCanvas() {
    if (canvasEl && canvasCtx) {
      canvasCtx.clearRect(0, 0, canvasEl.width, canvasEl.height);
    }
    if (metaEl) metaEl.textContent = "";
  }

  function hideOverlay(markDismissed) {
    if (document.fullscreenElement === overlay) {
      document.exitFullscreen?.().catch(() => {});
    }
    if (markDismissed && watchingShare) {
      dismissedSenders.add(watchingShare.senderId);
    }
    watchingShare = null;
    state.watchingScreenSenderId = null;
    overlay?.classList.add("hidden");
    clearCanvas();
    getInvoke()?.("watch_screen_share", { senderId: null }).catch(() => {});
    updateFullscreenLabel();
    renderDetails(true);
  }

  function watchPeer(senderId, senderNick) {
    if (!senderId || senderId === state.userId) return;
    dismissedSenders.delete(senderId);
    const info = activeShares.get(senderId);
    const nick = senderNick || info?.senderNick || getUser(senderId)?.nick || `#${senderId}`;
    watchingShare = { senderId, shareId: info?.shareId || 0 };
    state.watchingScreenSenderId = senderId;
    if (title) {
      title.textContent = t("screenShare.sharingFrom", { nick });
    }
    overlay?.classList.remove("hidden");
    getInvoke()?.("watch_screen_share", { senderId }).catch(console.error);
    renderDetails(true);
  }

  async function pullLatestFrame() {
    if (framePullRunning) {
      framePullQueued = true;
      return;
    }
    const inv = getInvoke();
    if (!inv || !canvasEl || !canvasCtx) return;
    framePullRunning = true;
    try {
      do {
        framePullQueued = false;
        const buf = await inv("take_screen_frame");
        if (!buf || typeof buf.byteLength !== "number" || buf.byteLength <= 21) continue;
        const view = new DataView(buf);
        const frameShareId = Number(view.getBigUint64(0, false));
        const senderId = view.getUint32(8, false);
        const width = view.getUint16(16, false);
        const height = view.getUint16(18, false);
        const codec = view.getUint8(20);
        if (senderId === state.userId || dismissedSenders.has(senderId)) continue;
        if (!watchingShare) {
          watchPeer(senderId, getUser(senderId)?.nick);
        } else if (watchingShare.senderId !== senderId) {
          continue;
        }
        watchingShare.shareId = frameShareId;
        if (overlay?.classList.contains("hidden")) continue;

        const mime = codec === 2 ? "image/webp" : "image/jpeg";
        const blob = new Blob([new Uint8Array(buf, 21)], { type: mime });
        const bitmap = await createImageBitmap(blob);
        try {
          if (canvasEl.width !== width || canvasEl.height !== height) {
            canvasEl.width = width;
            canvasEl.height = height;
          }
          canvasCtx.drawImage(bitmap, 0, 0, width, height);
        } finally {
          bitmap.close();
        }

        rxFpsCount++;
        const now = performance.now();
        if (now - rxFpsWindowStart >= 1000) {
          rxLastFps = Math.round((rxFpsCount * 1000) / (now - rxFpsWindowStart));
          rxFpsCount = 0;
          rxFpsWindowStart = now;
        }
        if (metaEl) {
          metaEl.textContent = `${width}×${height}${rxLastFps > 0 ? ` · ${rxLastFps} FPS` : ""}`;
        }
      } while (framePullQueued);
    } catch (err) {
      console.error("[screen-share] render failed:", err);
    } finally {
      framePullRunning = false;
    }
  }

  button?.addEventListener("click", () => {
    if (stream) stopSharing();
    else openShareModal();
  });
  audioModeSelect?.addEventListener("change", updateAudioAppVisibility);
  audioRefreshBtn?.addEventListener("click", refreshAudioSources);
  shareForm?.addEventListener("submit", async (e) => {
    e.preventDefault();
    const res = resSelect?.value || "max";
    const fpsVal = fpsSelect?.value || "max";
    const fps = fpsVal === "max" ? (state.screenShare?.maxFps || 60) : Number(fpsVal);
    const mode = audioModeSelect?.value || "app";
    const selectedPid = mode === "app" ? Number(audioAppSelect?.value || 0) : null;
    if (mode === "app" && !selectedPid) {
      alert(t("screenShare.pickAppWarning"));
      return;
    }
    shareModal?.classList.add("hidden");
    await startSharingWithOptions({
      res,
      fps,
      audioMode: mode,
      targetPid: selectedPid || null,
    });
  });

  volumeInput?.addEventListener("input", () => {
    const pct = Number(volumeInput.value);
    if (volumeVal) volumeVal.textContent = `${pct}%`;
    getInvoke()?.("set_screen_audio_gain", { gain: pct / 100 }).catch(() => {});
  });
  closeButton?.addEventListener("click", (e) => {
    e.stopPropagation();
    hideOverlay(true);
  });
  fullscreenButton?.addEventListener("click", (e) => {
    e.stopPropagation();
    toggleFullscreen();
  });
  canvasEl?.addEventListener("dblclick", toggleFullscreen);
  document.addEventListener("fullscreenchange", updateFullscreenLabel);
  window.addEventListener("squad:lang-changed", () => {
    updateShareButtonUi();
    updateFullscreenLabel();
  });

  const listen = getListen();
  if (listen) {
    listen("squad:screen-share-started", ({ payload }) => {
      if (!payload || payload.senderId === state.userId) return;
      activeShares.set(payload.senderId, {
        shareId: payload.shareId,
        senderNick: payload.senderNick,
        hasAppAudio: Boolean(payload.hasAppAudio),
      });
      dismissedSenders.delete(payload.senderId);
      if (!watchingShare) {
        watchPeer(payload.senderId, payload.senderNick);
      }
    });
    listen("squad:screen-frame-ready", ({ payload }) => {
      if (!payload || payload.senderId === state.userId) return;
      if (dismissedSenders.has(payload.senderId)) return;
      return pullLatestFrame();
    });
    listen("squad:screen-share-stopped", ({ payload }) => {
      if (!payload) return;
      activeShares.delete(payload.senderId);
      dismissedSenders.delete(payload.senderId);
      if (watchingShare && watchingShare.senderId === payload.senderId) {
        hideOverlay(false);
      }
    });
  }

  window.squadScreenShare = {
    watchPeer,
    stopWatching: () => hideOverlay(true),
    stopSharing,
    handleEscape: () => {
      if (overlay && !overlay.classList.contains("hidden")) {
        if (document.fullscreenElement === overlay) {
          document.exitFullscreen?.().catch(() => {});
        } else {
          hideOverlay(true);
        }
      }
    },
    onRoomChanged: () => {
      activeShares.clear();
      dismissedSenders.clear();
      if (watchingShare) hideOverlay(false);
      if (stream) stopSharing();
    },
    onDisconnected: () => {
      activeShares.clear();
      dismissedSenders.clear();
      if (watchingShare) hideOverlay(false);
      if (stream) stopSharing();
    },
  };
  updateShareButtonUi();
})();
