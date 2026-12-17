(() => {
  const youtube = location.hostname.endsWith(".youtube.com");
  const source = youtube ? "YouTube" : "Bilibili";
  const tlApi = globalThis.__xzTimeline;
  const roots = new Set([document]);
  const styles = new Map();
  const boundVideos = new WeakSet();
  let settings = {};
  let url = location.href;
  let lastKey = "", lastTime = 0, stale = "", lastText = "";
  let timer, interval, stopped = false;
  let lastTimeUpdateAt = 0;

  // Per-video intercepted subtitle timeline cache (drives captions when browser is minimized or tab hidden).
  const timeline = {
    videoKey: "",
    primary: [],
    secondary: [],
    primaryUrl: "",
    secondaryUrl: "",
    captionsSeenInDom: false,
  };

  // Tracks stale/frozen DOM captions when a hidden tab has no timeline yet.
  let domFreezeText = "";
  let domFreezeVideoTime = -1;

  const observer = new MutationObserver(records => {
    for (const record of records) {
      for (const node of record.addedNodes) {
        if (node.nodeType === Node.ELEMENT_NODE) discover(node);
      }
    }
    schedule();
  });

  function currentVideoKey() {
    try {
      const u = new URL(location.href);
      if (youtube) {
        const v = u.searchParams.get("v");
        if (v) return `yt:${v}`;
        const shorts = u.pathname.match(/^\/shorts\/([^/?#]+)/);
        if (shorts) return `yt:${shorts[1]}`;
        const live = u.pathname.match(/^\/live\/([^/?#]+)/);
        if (live) return `yt:${live[1]}`;
        return `yt:${u.pathname}`;
      }
      const p = u.searchParams.get("p") || "1";
      return `bili:${u.pathname}:${p}`;
    } catch {
      return location.href;
    }
  }

  function isBackgroundLike() {
    return document.hidden || (typeof document.hasFocus === "function" && !document.hasFocus());
  }

  function bindVideo(video) {
    if (!video || boundVideos.has(video)) return;
    boundVideos.add(video);
    video.addEventListener("timeupdate", () => {
      if (stopped || !settings.enabled || !settings.hasToken) return;
      const now = Date.now();
      // In hidden/minimized or unfocused background tabs Chromium throttles timers, so drive
      // directly from the audio pipeline's `timeupdate` (~4Hz) with zero timer dependency.
      if (isBackgroundLike()) {
        if (now - lastTimeUpdateAt >= 150) {
          lastTimeUpdateAt = now;
          sample();
        }
      } else if (now - lastTimeUpdateAt >= 120) {
        lastTimeUpdateAt = now;
        schedule();
      }
    });
    for (const ev of ["play", "pause", "seeked", "ended"]) {
      video.addEventListener(ev, () => {
        if (stopped || !settings.enabled || !settings.hasToken) return;
        sample();
      });
    }
  }

  function discover(node) {
    if (!node) return;
    function inspect(element) {
      if (!element) return;
      if (element.tagName === "VIDEO") bindVideo(element);
      const root = element.shadowRoot;
      if (!root || roots.has(root)) return;
      roots.add(root);
      observe(root);
      discover(root);
    }
    inspect(node);
    if (typeof node.querySelectorAll === "function") {
      for (const element of node.querySelectorAll("*")) inspect(element);
    }
  }

  function observe(root) {
    if (!root) return;
    const target = root === document ? document.documentElement : root;
    if (!target) return;
    observer.observe(target, { childList: true, subtree: true, characterData: true });
    visibility(root);
  }

  function queryAllDeep(selector) {
    return Array.from(roots).flatMap(root => Array.from(root.querySelectorAll(selector)));
  }

  function visibility(root) {
    const style = styles.get(root);
    if (!settings.enabled || !settings.hasToken || !settings.hidePageCaptions || stopped) {
      style?.remove();
      styles.delete(root);
    } else if (!style?.isConnected) {
      const rule = document.createElement("style");
      rule.textContent = `
        .ytp-caption-window-container, .ytp-caption-segment,
        .bpx-player-subtitle-panel-wrap, .bpx-player-subtitle-panel-text,
        .bilibili-player-video-subtitle-item-text {
          opacity: 0 !important; pointer-events: none !important;
        }
        video::cue { color: transparent !important; background: transparent !important; text-shadow: none !important; }`;
      const host = root === document ? (document.head || document.documentElement) : (root.head || root);
      if (host) {
        host.appendChild(rule);
        styles.set(root, rule);
      }
    }
  }

  const clean = text => text.replace(/\s+/g, " ").trim();
  const texts = nodes => Array.from(nodes, node => clean(node.textContent)).filter(Boolean);

  function youtubeLines() {
    const lines = queryAllDeep(".ytp-caption-window-container .caption-visual-line")
      .map(line => texts(line.querySelectorAll(".ytp-caption-segment")).join(" ") || clean(line.textContent))
      .filter(Boolean);
    if (lines.length) return lines;
    return [texts(queryAllDeep(".ytp-caption-segment")).join(" ")].filter(Boolean);
  }

  function bilibiliLines() {
    const major = texts(queryAllDeep(".bpx-player-subtitle-panel-major-group .bpx-player-subtitle-panel-text"));
    const minor = texts(queryAllDeep(".bpx-player-subtitle-panel-minor-group .bpx-player-subtitle-panel-text"));
    if (major.length || minor.length) return [major.join(" "), minor.join(" ")].filter(Boolean);
    return texts(queryAllDeep(".bpx-player-subtitle-panel-text, .bilibili-player-video-subtitle-item-text"));
  }

  function trackLines(video) {
    const lines = [];
    for (const track of video?.textTracks || []) {
      if (!["captions", "subtitles"].includes(track.kind)) continue;
      for (const cue of track.activeCues || []) {
        const text = cue.getCueAsHTML?.().textContent || cue.text || "";
        lines.push(...text.split(/\r?\n/).map(clean).filter(Boolean));
      }
    }
    return lines;
  }

  function isYouTubeCcExplicitlyOff() {
    if (!youtube) return false;
    const btn = document.querySelector(".ytp-subtitles-button");
    return btn ? btn.getAttribute("aria-pressed") === "false" : false;
  }

  function hasTimeline() {
    return timeline.primary.length > 0 || timeline.secondary.length > 0;
  }

  function clearTimeline() {
    timeline.videoKey = "";
    timeline.primary = [];
    timeline.secondary = [];
    timeline.primaryUrl = "";
    timeline.secondaryUrl = "";
    timeline.captionsSeenInDom = false;
    domFreezeText = "";
    domFreezeVideoTime = -1;
    void send({ type: "TIMELINE_STATUS", count: 0, dual: false });
  }

  function requestSyncCache() {
    try {
      window.postMessage({ __xzCcContent: true, type: "SYNC_CACHE" }, window.location.origin);
    } catch {
      // ignore
    }
  }

  function requestProbe() {
    try {
      window.postMessage({ __xzCcContent: true, type: "PROBE_TRACKS" }, window.location.origin);
    } catch {
      // ignore
    }
  }

  function stop() {
    stopped = true;
    observer.disconnect();
    clearInterval(interval);
    clearTimeout(timer);
    roots.forEach(visibility);
  }

  async function send(message) {
    try {
      return await chrome.runtime.sendMessage(message);
    } catch (error) {
      if (/context invalidated/i.test(String(error)) || !globalThis.chrome?.runtime?.id) stop();
    }
  }

  function push(text = "", secondary = "", playing = false, mode = "dom") {
    if (stopped || !settings.enabled || !settings.hasToken) return;
    const payload = {
      source,
      active: !!text,
      text,
      secondary: settings.dualLine ? secondary : "",
      mode,
    };
    const key = JSON.stringify([payload, playing && payload.active]);
    if (lastKey === key && (!text || Date.now() - lastTime < 2200)) return;
    lastKey = key;
    lastTime = Date.now();
    lastText = text;
    void send({ type: "CC_UPDATE", payload, playing });
  }

  function navigate() {
    url = location.href;
    if (stopped || !settings.enabled || !settings.hasToken) return;
    stale = lastText || stale;
    // On YouTube SPA navigations, `/api/timedtext` for the new video often arrives BEFORE
    // `yt-navigate-finish` fires. Preserve the already-intercepted timeline if its videoKey
    // already matches the new page!
    const nextKey = currentVideoKey();
    if (!timeline.videoKey || (youtube && timeline.videoKey !== nextKey) || !youtube) {
      clearTimeline();
    }
    push();
    requestSyncCache();
    setTimeout(requestProbe, 900);
    schedule();
  }

  function pickVideos() {
    const videos = queryAllDeep("video");
    for (const v of videos) bindVideo(v);
    if (youtube) {
      const mainVideo = document.querySelector("#movie_player video.html5-main-video");
      if (mainVideo) {
        bindVideo(mainVideo);
        const playingMain = !mainVideo.paused && !mainVideo.ended ? mainVideo : null;
        return {
          playing: playingMain || videos.find(video => !video.paused && !video.ended),
          activeVideo: playingMain || mainVideo,
        };
      }
    }
    const playing = videos.find(video => !video.paused && !video.ended);
    return { playing, activeVideo: playing || videos[0] };
  }

  function sample() {
    timer = undefined;
    if (stopped || !settings.enabled || !settings.hasToken) return;
    if (location.href !== url) return navigate();

    const { playing, activeVideo } = pickVideos();

    // When minimized or switched to another tab (`document.hidden === true`), YouTube/Bilibili
    // freeze DOM captions on the last visible sentence. Unconditionally drive from the cached
    // subtitle timeline using `video.currentTime` instead of reading the stale DOM.
    if (document.hidden) {
      if (!playing) {
        push("", "", false, "dom");
        return;
      }
      if (isYouTubeCcExplicitlyOff()) {
        push("", "", true, "dom");
        return;
      }
      if (hasTimeline() && tlApi) {
        const resolved = tlApi.resolveDualLines(
          timeline.primary,
          timeline.secondary,
          playing.currentTime,
        );
        stale = "";
        push(resolved.text, resolved.secondary, true, "timeline");
        return;
      }
      // No timeline yet while hidden: sync/probe active player tracks immediately, and guard against
      // endlessly heartbeating a frozen DOM sentence if video time keeps advancing.
      requestSyncCache();
      let lines = youtube ? youtubeLines() : bilibiliLines();
      if (!lines.length) lines = trackLines(playing);
      const [text = "", ...rest] = lines;
      if (text) {
        if (text !== domFreezeText) {
          domFreezeText = text;
          domFreezeVideoTime = playing.currentTime;
        } else if (domFreezeVideoTime >= 0 && Math.abs(playing.currentTime - domFreezeVideoTime) > 6.0) {
          push("", "", true, "dom");
          return;
        }
      }
      if (stale && text === stale) return;
      stale = "";
      push(text, rest.join(" "), true, "dom");
      return;
    }

    // Visible (or unfocused/occluded) tab: prefer live DOM captions, but if the browser is
    // unfocused and DOM captions freeze or disappear while video keeps advancing, seamlessly
    // switch to the cached subtitle timeline.
    const unfocused = isBackgroundLike();
    let lines = youtube ? youtubeLines() : bilibiliLines();
    if (lines.length) {
      timeline.captionsSeenInDom = true;
      const [text = "", ...rest] = lines;
      const nowVideoTime = activeVideo ? activeVideo.currentTime : -1;
      if (text !== domFreezeText) {
        domFreezeText = text;
        domFreezeVideoTime = nowVideoTime;
      } else if (
        unfocused &&
        playing &&
        hasTimeline() &&
        !isYouTubeCcExplicitlyOff() &&
        tlApi &&
        domFreezeVideoTime >= 0 &&
        Math.abs(playing.currentTime - domFreezeVideoTime) > 4.0
      ) {
        const resolved = tlApi.resolveDualLines(
          timeline.primary,
          timeline.secondary,
          playing.currentTime,
        );
        stale = "";
        push(resolved.text, resolved.secondary, true, "timeline");
        return;
      }
      if (stale && text === stale) return;
      stale = "";
      push(text, rest.join(" "), !!playing, "dom");
      return;
    }

    lines = trackLines(activeVideo);
    if (lines.length) {
      const [text = "", ...rest] = lines;
      if (stale && text === stale) return;
      stale = "";
      push(text, rest.join(" "), !!playing, "dom");
      return;
    }

    if (playing && hasTimeline() && !isYouTubeCcExplicitlyOff() && tlApi) {
      const resolved = tlApi.resolveDualLines(
        timeline.primary,
        timeline.secondary,
        playing.currentTime,
      );
      if (resolved.text) {
        stale = "";
        push(resolved.text, resolved.secondary, true, "timeline");
        return;
      }
    } else if (playing && !hasTimeline() && !isYouTubeCcExplicitlyOff()) {
      requestSyncCache();
    }

    push("", "", !!playing, "dom");
  }

  function schedule() {
    if (!stopped && timer === undefined) timer = setTimeout(sample, 75);
  }

  function handleHookMessage(event) {
    if (event.source !== window || event.origin !== window.location.origin) return;
    const msg = event.data;
    if (!msg || !msg.__xzCcHook || msg.type !== "TRACK_RAW" || !tlApi) return;
    if (msg.source !== source) return;

    const videoKey = String(msg.videoKey || "");
    if (videoKey && timeline.videoKey && videoKey !== timeline.videoKey) {
      clearTimeline();
    }
    if (videoKey) timeline.videoKey = videoKey;

    if (youtube) {
      const parsed = tlApi.parseYouTubeTimedText(msg.raw, msg.url || "");
      if (!parsed.cues.length) return;
      const isSecondary = msg.role === "secondary" || parsed.isTranslated;
      if (isSecondary) {
        timeline.secondary = parsed.cues;
        timeline.secondaryUrl = msg.url || "";
      } else {
        timeline.primary = parsed.cues;
        timeline.primaryUrl = msg.url || "";
      }
    } else {
      const cues = tlApi.parseBilibiliSubtitle(msg.raw);
      if (!cues.length) return;
      const trackUrl = msg.url || "";
      if (msg.role === "secondary") {
        timeline.secondary = cues;
        timeline.secondaryUrl = trackUrl;
      } else if (msg.role === "primary" || !timeline.primary.length || timeline.primaryUrl === trackUrl) {
        timeline.primary = cues;
        timeline.primaryUrl = trackUrl;
      } else if (!timeline.secondary.length || timeline.secondaryUrl === trackUrl) {
        timeline.secondary = cues;
        timeline.secondaryUrl = trackUrl;
      } else {
        // User switched subtitle language: replace primary track cleanly.
        timeline.primary = cues;
        timeline.primaryUrl = trackUrl;
      }
    }

    const totalCount = Math.max(timeline.primary.length, timeline.secondary.length);
    void send({
      type: "TIMELINE_STATUS",
      count: totalCount,
      dual: timeline.primary.length > 0 && timeline.secondary.length > 0,
    });
    if (isBackgroundLike()) sample();
  }

  function apply(next) {
    if (!next || stopped) return;
    const wasActive = settings.enabled && settings.hasToken;
    settings = next;
    if (!settings.enabled || !settings.hasToken) {
      observer.disconnect();
      roots.forEach(visibility);
      roots.clear();
      roots.add(document);
    } else if (!wasActive) {
      observe(document);
      discover(document);
      requestSyncCache();
    } else {
      roots.forEach(visibility);
    }
    lastKey = "";
    schedule();
  }

  chrome.runtime.onMessage.addListener(message => {
    if (message.type === "SETTINGS") apply(message.settings);
  });
  window.addEventListener("message", handleHookMessage);
  document.addEventListener("DOMContentLoaded", () => {
    if (stopped || !settings.enabled || !settings.hasToken) return;
    observe(document);
    discover(document);
    requestSyncCache();
    schedule();
  });
  document.addEventListener("visibilitychange", () => {
    if (stopped || !settings.enabled || !settings.hasToken) return;
    if (document.hidden && !hasTimeline()) requestSyncCache();
    if (!document.hidden) {
      domFreezeText = "";
      domFreezeVideoTime = -1;
    }
    sample();
  });
  window.addEventListener("blur", () => {
    if (stopped || !settings.enabled || !settings.hasToken) return;
    if (!hasTimeline()) requestSyncCache();
    sample();
  });
  window.addEventListener("focus", () => {
    if (stopped || !settings.enabled || !settings.hasToken) return;
    domFreezeText = "";
    domFreezeVideoTime = -1;
    sample();
  });
  document.addEventListener("yt-navigate-finish", navigate);
  window.addEventListener("popstate", navigate);
  window.addEventListener("pagehide", () => push());
  interval = setInterval(() => {
    if (!settings.enabled || !settings.hasToken) return;
    let detached = false;
    for (const root of roots) {
      if (root.host && !root.host.isConnected) {
        roots.delete(root);
        styles.get(root)?.remove();
        styles.delete(root);
        detached = true;
      }
    }
    if (detached) {
      observer.disconnect();
      roots.forEach(observe);
    }
    for (const host of queryAllDeep("#bilibili-player, #bilibiliPlayer, .bpx-player-container, #movie_player, bpx-player")) {
      if (host.shadowRoot && !roots.has(host.shadowRoot)) discover(host);
    }
    if (location.href !== url) navigate();
    else if (isBackgroundLike()) sample();
    else schedule();
  }, 1000);
  send({ type: "GET_SETTINGS" }).then(result => apply(result?.settings));
})();
