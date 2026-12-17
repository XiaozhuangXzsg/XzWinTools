(() => {
  if (window.__xzCcPageHookInstalled) return;
  window.__xzCcPageHookInstalled = true;

  const ORIGIN = window.location.origin;
  const IS_YOUTUBE = /(?:^|\.)youtube\.com$/i.test(window.location.hostname);
  const IS_BILIBILI = /(?:^|\.)bilibili\.com$/i.test(window.location.hostname);
  if (!IS_YOUTUBE && !IS_BILIBILI) return;

  const MAX_RAW_CHARS = 2 * 1024 * 1024;
  const origFetch = window.fetch.bind(window);
  const origXhrOpen = XMLHttpRequest.prototype.open;
  const origXhrSend = XMLHttpRequest.prototype.send;

  let lastVideoKey = "";
  let sentUrls = new Set();
  let cachedTracks = new Map();
  let biliCatalog = [];
  let lastProbeAt = 0;
  let lastReloadAt = 0;

  function currentVideoId() {
    try {
      const u = new URL(window.location.href);
      const v = u.searchParams.get("v");
      if (v) return v;
      const shorts = u.pathname.match(/^\/shorts\/([^/?#]+)/);
      if (shorts) return shorts[1];
      const live = u.pathname.match(/^\/live\/([^/?#]+)/);
      if (live) return live[1];
    } catch {
      // ignore
    }
    return "";
  }

  function currentVideoKey() {
    try {
      if (IS_YOUTUBE) {
        const vid = currentVideoId();
        if (vid) return `yt:${vid}`;
        const u = new URL(window.location.href);
        return `yt:${u.pathname}`;
      }
      if (IS_BILIBILI) {
        const u = new URL(window.location.href);
        const p = u.searchParams.get("p") || "1";
        const st = window.__INITIAL_STATE__;
        const bvid = st?.bvid || st?.videoData?.bvid || u.pathname;
        const cid = st?.cid || st?.videoData?.cid || "";
        return `bili:${bvid}:${p}:${cid}`;
      }
    } catch {
      // ignore
    }
    return window.location.href;
  }

  function syncVideoKey() {
    const key = currentVideoKey();
    if (key !== lastVideoKey) {
      lastVideoKey = key;
      sentUrls = new Set();
      cachedTracks = new Map();
      biliCatalog = [];
    }
    return key;
  }

  function postToContent(payload) {
    try {
      window.postMessage({ __xzCcHook: true, ...payload }, ORIGIN);
    } catch {
      // ignore
    }
  }

  function replayCachedTracks() {
    syncVideoKey();
    let count = 0;
    for (const payload of cachedTracks.values()) {
      postToContent(payload);
      count++;
    }
    return count;
  }

  function normalizeHttpsUrl(rawUrl) {
    if (!rawUrl || typeof rawUrl !== "string") return "";
    if (rawUrl.startsWith("//")) return `https:${rawUrl}`;
    return rawUrl;
  }

  function resolveUrl(input) {
    if (typeof input === "string") return input;
    if (input instanceof URL) return input.href;
    if (input && typeof input.url === "string") return input.url;
    return "";
  }

  function isYouTubeCaptionUrl(url) {
    return typeof url === "string" && /\/api\/timedtext\b/i.test(url);
  }

  function isBilibiliSubtitleUrl(url) {
    return typeof url === "string" && /\/bfs\/(?:ai_)?subtitle\//i.test(url);
  }

  function isBilibiliPlayerV2Url(url) {
    return typeof url === "string" && /\/x\/player\/(?:wbi\/)?v2\b/i.test(url);
  }

  function looksLikeYouTubeTrack(raw) {
    const t = String(raw || "").trim();
    if (!t) return false;
    return t.startsWith("{") || t.startsWith("<") || /^WEBVTT\b/i.test(t);
  }

  function youtubeUrlMatchesCurrentVideo(url) {
    const vid = currentVideoId();
    if (!vid) return true;
    try {
      const u = new URL(url, ORIGIN);
      const urlV = u.searchParams.get("v");
      return !urlV || urlV === vid;
    } catch {
      return true;
    }
  }

  function emitTrackRaw(source, url, raw, meta = {}) {
    if (typeof raw !== "string" || !raw.trim() || raw.length > MAX_RAW_CHARS) return false;
    if (source === "YouTube") {
      if (!looksLikeYouTubeTrack(raw)) return false;
      if (!youtubeUrlMatchesCurrentVideo(url)) return false;
    }
    const videoKey = syncVideoKey();
    const dedupeKey = `${videoKey}|${url}|${meta.role || ""}`;
    const payload = {
      type: "TRACK_RAW",
      source,
      videoKey,
      url,
      raw,
      ...meta,
    };
    cachedTracks.set(dedupeKey, payload);
    if (sentUrls.has(dedupeKey)) {
      postToContent(payload);
      return true;
    }
    sentUrls.add(dedupeKey);
    postToContent(payload);
    return true;
  }

  function ingestBilibiliPlayerV2(raw) {
    try {
      const json = JSON.parse(raw);
      const list = json?.data?.subtitle?.subtitles;
      if (!Array.isArray(list) || !list.length) return;
      syncVideoKey();
      biliCatalog = list
        .map(item => ({
          lan: String(item?.lan || ""),
          lanDoc: String(item?.lan_doc || ""),
          url: normalizeHttpsUrl(item?.subtitle_url || ""),
        }))
        .filter(item => item.url);
    } catch {
      // ignore
    }
  }

  function handleResponseText(url, raw) {
    if (!url || typeof raw !== "string" || !raw) return;
    if (IS_YOUTUBE && isYouTubeCaptionUrl(url)) {
      emitTrackRaw("YouTube", url, raw);
    } else if (IS_BILIBILI) {
      if (isBilibiliSubtitleUrl(url)) {
        const matched = biliCatalog.find(item => url.includes(item.url) || item.url.includes(url));
        emitTrackRaw("Bilibili", url, raw, {
          lang: matched?.lan || "",
          label: matched?.lanDoc || "",
        });
      } else if (isBilibiliPlayerV2Url(url)) {
        ingestBilibiliPlayerV2(raw);
      }
    }
  }

  // Non-invasive fetch hook (clones only caption/player metadata responses).
  window.fetch = function hookedFetch(input, init) {
    const reqUrl = resolveUrl(input);
    const interesting =
      (IS_YOUTUBE && isYouTubeCaptionUrl(reqUrl)) ||
      (IS_BILIBILI && (isBilibiliSubtitleUrl(reqUrl) || isBilibiliPlayerV2Url(reqUrl)));
    const promise = origFetch(input, init);
    if (interesting) {
      promise
        .then(res => {
          if (!res || !res.ok) return;
          return res.clone().text().then(text => handleResponseText(res.url || reqUrl, text));
        })
        .catch(() => {});
    }
    return promise;
  };

  function extractXhrText(xhr, onText) {
    try {
      const rt = xhr.responseType || "";
      if (rt === "" || rt === "text") {
        if (typeof xhr.responseText === "string") onText(xhr.responseText);
      } else if (rt === "json") {
        if (xhr.response != null) onText(JSON.stringify(xhr.response));
      } else if (rt === "arraybuffer") {
        if (xhr.response instanceof ArrayBuffer) {
          onText(new TextDecoder("utf-8").decode(new Uint8Array(xhr.response)));
        }
      } else if (rt === "blob") {
        if (xhr.response && typeof xhr.response.text === "function") {
          xhr.response.text().then(onText).catch(() => {});
        }
      }
    } catch {
      // ignore
    }
  }

  // Non-invasive XHR hook (supports text, json, arraybuffer, and blob responseType).
  XMLHttpRequest.prototype.open = function hookedOpen(method, url, ...rest) {
    this.__xzCcUrl = resolveUrl(url) || String(url || "");
    return origXhrOpen.call(this, method, url, ...rest);
  };

  XMLHttpRequest.prototype.send = function hookedSend(...args) {
    const url = this.__xzCcUrl || "";
    const interesting =
      (IS_YOUTUBE && isYouTubeCaptionUrl(url)) ||
      (IS_BILIBILI && (isBilibiliSubtitleUrl(url) || isBilibiliPlayerV2Url(url)));
    if (interesting) {
      this.addEventListener("load", () => {
        try {
          if (this.status >= 200 && this.status < 300) {
            const finalUrl = this.responseURL || url;
            extractXhrText(this, text => handleResponseText(finalUrl, text));
          }
        } catch {
          // ignore
        }
      });
    }
    return origXhrSend.apply(this, args);
  };

  async function fetchYouTubeTrackText(url) {
    try {
      const res = await origFetch(url, { credentials: "same-origin" });
      if (!res.ok) return "";
      const text = await res.text();
      return looksLikeYouTubeTrack(text) ? text : "";
    } catch {
      return "";
    }
  }

  async function probeYouTubeFromPerformance() {
    try {
      const entries = performance.getEntriesByType?.("resource") || [];
      if (!entries.length) return false;
      const vid = currentVideoId();
      let latestPrimary = "";
      let latestTranslated = "";
      for (let i = entries.length - 1; i >= 0; i--) {
        const name = entries[i]?.name;
        if (!isYouTubeCaptionUrl(name)) continue;
        if (vid && !youtubeUrlMatchesCurrentVideo(name)) continue;
        let hasTlang = false;
        try {
          hasTlang = Boolean(new URL(name, ORIGIN).searchParams.get("tlang"));
        } catch {
          hasTlang = false;
        }
        if (hasTlang) {
          if (!latestTranslated) latestTranslated = name;
        } else if (!latestPrimary) {
          latestPrimary = name;
        }
        if (latestPrimary && latestTranslated) break;
      }
      let ok = false;
      for (const [targetUrl, role] of [
        [latestPrimary, "primary"],
        [latestTranslated, "secondary"],
      ]) {
        if (!targetUrl) continue;
        const text = await fetchYouTubeTrackText(targetUrl);
        if (text && emitTrackRaw("YouTube", targetUrl, text, { role })) {
          ok = true;
        }
      }
      return ok;
    } catch {
      return false;
    }
  }

  async function probeYouTubeTracks() {
    try {
      if (replayCachedTracks() > 0) return;
      // 1. Prefer real player-issued `/api/timedtext` URLs from PerformanceResourceTiming
      //    because they carry YouTube's live PoToken (`pot`) and session signature.
      if (await probeYouTubeFromPerformance()) return;

      const player = document.getElementById("movie_player");
      const resp =
        (typeof player?.getPlayerResponse === "function" ? player.getPlayerResponse() : null) ||
        window.ytInitialPlayerResponse;
      const tracks = resp?.captions?.playerCaptionsTracklistRenderer?.captionTracks;
      if (!Array.isArray(tracks) || !tracks.length) return;

      let activeOpt = null;
      try {
        if (typeof player?.getOption === "function") {
          activeOpt = player.getOption("captions", "track");
        }
      } catch {
        activeOpt = null;
      }

      const pick =
        (activeOpt?.vssId && tracks.find(t => t.vssId === activeOpt.vssId)) ||
        (activeOpt?.languageCode && tracks.find(t => t.languageCode === activeOpt.languageCode)) ||
        tracks.find(t => t.kind !== "asr") ||
        tracks[0];
      if (!pick?.baseUrl) return;

      let fetchedPrimary = false;
      const baseRaw = new URL(pick.baseUrl, ORIGIN).toString();
      const candidates = [];
      for (const fmt of ["json3", "srv3", ""]) {
        const u = new URL(baseRaw);
        if (fmt) u.searchParams.set("fmt", fmt);
        candidates.push(u.toString());
      }
      let workingPrimaryUrl = "";
      for (const candidateUrl of candidates) {
        const text = await fetchYouTubeTrackText(candidateUrl);
        if (text) {
          emitTrackRaw("YouTube", candidateUrl, text, {
            role: "primary",
            lang: pick.languageCode || "",
          });
          workingPrimaryUrl = candidateUrl;
          fetchedPrimary = true;
          break;
        }
      }

      const tlang = activeOpt?.translationLanguage?.languageCode;
      if (fetchedPrimary && tlang && tlang !== pick.languageCode) {
        const trans = new URL(workingPrimaryUrl);
        trans.searchParams.set("tlang", tlang);
        const transUrl = trans.toString();
        const text = await fetchYouTubeTrackText(transUrl);
        if (text) {
          emitTrackRaw("YouTube", transUrl, text, { role: "secondary", lang: tlang });
        }
      }

      // 2. If direct fetch returned empty (YouTube PoToken required), gently ask the player
      //    to reload its active captions track so our fetch/XHR hook captures the signed response.
      if (!fetchedPrimary && typeof player?.setOption === "function") {
        const btn = document.querySelector(".ytp-subtitles-button");
        const ccEnabled = !btn || btn.getAttribute("aria-pressed") !== "false";
        const now = Date.now();
        if (ccEnabled && now - lastReloadAt >= 8000) {
          lastReloadAt = now;
          try {
            player.setOption("captions", "reload", true);
          } catch {
            // ignore
          }
        }
      }
    } catch {
      // ignore probe failure
    }
  }

  async function probeBilibiliTracks() {
    try {
      let list = biliCatalog.slice();
      if (!list.length) {
        const st = window.__INITIAL_STATE__;
        const bvid = st?.bvid || st?.videoData?.bvid;
        const cid = st?.cid || st?.videoData?.cid;
        if (bvid && cid) {
          const apiUrl = `https://api.bilibili.com/x/player/wbi/v2?bvid=${encodeURIComponent(bvid)}&cid=${encodeURIComponent(cid)}`;
          const res = await origFetch(apiUrl, { credentials: "include" });
          if (res.ok) {
            const raw = await res.text();
            ingestBilibiliPlayerV2(raw);
            list = biliCatalog.slice();
          }
        }
      }
      if (!list.length) return;
      // Fetch primary track (and secondary track if bilingual tracks exist).
      const zh = list.find(t => /^zh/i.test(t.lan));
      const primary = zh || list[0];
      const secondary = list.find(t => t.url !== primary.url && t.lan !== primary.lan) || null;
      const targets = [
        { item: primary, role: "primary" },
        ...(secondary ? [{ item: secondary, role: "secondary" }] : []),
      ];
      for (const { item, role } of targets) {
        const res = await origFetch(item.url);
        if (res.ok) {
          const raw = await res.text();
          emitTrackRaw("Bilibili", item.url, raw, {
            role,
            lang: item.lan,
            label: item.lanDoc,
          });
        }
      }
    } catch {
      // ignore probe failure
    }
  }

  window.addEventListener("message", event => {
    if (event.source !== window || event.origin !== ORIGIN) return;
    const msg = event.data;
    if (!msg || !msg.__xzCcContent) return;
    if (msg.type === "SYNC_CACHE") {
      if (replayCachedTracks() === 0) {
        const now = Date.now();
        if (now - lastProbeAt >= 1200) {
          lastProbeAt = now;
          if (IS_YOUTUBE) void probeYouTubeTracks();
          else if (IS_BILIBILI) void probeBilibiliTracks();
        }
      }
      return;
    }
    if (msg.type === "PROBE_TRACKS") {
      if (replayCachedTracks() > 0) return;
      const now = Date.now();
      if (now - lastProbeAt < 1200) return;
      lastProbeAt = now;
      syncVideoKey();
      if (IS_YOUTUBE) void probeYouTubeTracks();
      else if (IS_BILIBILI) void probeBilibiliTracks();
    }
  });
})();
