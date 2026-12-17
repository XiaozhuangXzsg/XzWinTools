(() => {
  const ENTITY_MAP = {
    "&amp;": "&",
    "&lt;": "<",
    "&gt;": ">",
    "&quot;": "\"",
    "&#39;": "'",
    "&apos;": "'",
    "&nbsp;": " ",
  };

  function decodeEntities(raw) {
    if (!raw || !raw.includes("&")) return String(raw || "");
    return String(raw)
      .replace(/&(amp|lt|gt|quot|apos|nbsp|#39);/g, m => ENTITY_MAP[m] || m)
      .replace(/&#x([0-9a-f]+);/gi, (_, hex) => {
        const cp = parseInt(hex, 16);
        return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : "";
      })
      .replace(/&#(\d+);/g, (_, dec) => {
        const cp = parseInt(dec, 10);
        return Number.isFinite(cp) && cp > 0 && cp <= 0x10ffff ? String.fromCodePoint(cp) : "";
      });
  }

  function normalizeText(raw) {
    return decodeEntities(raw)
      .replace(/[\u200B-\u200D\uFEFF]/g, "")
      .replace(/\r/g, "")
      .replace(/[ \t]+/g, " ")
      .replace(/\n{2,}/g, "\n")
      .trim();
  }

  function normalizeLine(raw) {
    return normalizeText(raw).replace(/\s+/g, " ").trim();
  }

  function finalizeCues(cues) {
    const valid = [];
    for (const cue of cues) {
      const start = Number(cue.start);
      let end = Number(cue.end);
      const text = normalizeText(cue.text);
      if (!Number.isFinite(start) || start < 0 || !text) continue;
      if (!Number.isFinite(end) || end <= start) end = start + 3.5;
      valid.push({ start, end, text });
    }
    valid.sort((a, b) => a.start - b.start || a.end - b.end);
    // Merge duplicate timestamps that carry identical text, and cap absurdly long durations
    // when a new non-overlapping cue begins shortly after.
    const merged = [];
    for (const cue of valid) {
      const prev = merged[merged.length - 1];
      if (prev && Math.abs(prev.start - cue.start) < 0.04) {
        if (prev.text === cue.text) {
          prev.end = Math.max(prev.end, cue.end);
          continue;
        }
        prev.text = `${prev.text}\n${cue.text}`;
        prev.end = Math.max(prev.end, cue.end);
        continue;
      }
      merged.push(cue);
    }
    return merged;
  }

  function parseVttTimestamp(token) {
    const parts = String(token || "").trim().replace(",", ".").split(":");
    if (parts.length < 2 || parts.length > 3) return NaN;
    const nums = parts.map(Number);
    if (nums.some(n => !Number.isFinite(n))) return NaN;
    return parts.length === 3
      ? nums[0] * 3600 + nums[1] * 60 + nums[2]
      : nums[0] * 60 + nums[1];
  }

  function parseWebVtt(rawText) {
    const cues = [];
    const blocks = String(rawText || "").replace(/\r/g, "").split(/\n{2,}/);
    for (const block of blocks) {
      const lines = block.split("\n").map(l => l.trim()).filter(Boolean);
      const arrowIdx = lines.findIndex(l => l.includes("-->"));
      if (arrowIdx < 0) continue;
      const [startTok, restTok] = lines[arrowIdx].split("-->");
      const endTok = (restTok || "").trim().split(/\s+/)[0];
      const start = parseVttTimestamp(startTok);
      const end = parseVttTimestamp(endTok);
      const body = lines
        .slice(arrowIdx + 1)
        .join("\n")
        .replace(/<[^>]+>/g, "");
      if (Number.isFinite(start) && Number.isFinite(end)) {
        cues.push({ start, end, text: body });
      }
    }
    return finalizeCues(cues);
  }

  function parseXmlAttr(attrs, name) {
    const re = new RegExp(`\\b${name}\\s*=\\s*["']([^"']+)["']`, "i");
    const match = re.exec(attrs);
    return match ? match[1] : "";
  }

  function parseYouTubeXml(rawText) {
    const cues = [];
    const pRe = /<p\b([^>]*)>([\s\S]*?)<\/p>/gi;
    let match;
    while ((match = pRe.exec(rawText)) !== null) {
      const tMs = Number(parseXmlAttr(match[1], "t"));
      const dMs = Number(parseXmlAttr(match[1], "d"));
      const text = match[2].replace(/<[^>]+>/g, "");
      if (Number.isFinite(tMs)) {
        const start = tMs / 1000;
        const end = Number.isFinite(dMs) && dMs > 0 ? (tMs + dMs) / 1000 : start + 3.5;
        cues.push({ start, end, text });
      }
    }
    if (cues.length) return finalizeCues(cues);

    const textRe = /<text\b([^>]*)>([\s\S]*?)<\/text>/gi;
    while ((match = textRe.exec(rawText)) !== null) {
      const start = Number(parseXmlAttr(match[1], "start"));
      const dur = Number(parseXmlAttr(match[1], "dur"));
      const text = match[2].replace(/<[^>]+>/g, "");
      if (Number.isFinite(start)) {
        const end = Number.isFinite(dur) && dur > 0 ? start + dur : start + 3.5;
        cues.push({ start, end, text });
      }
    }
    return finalizeCues(cues);
  }

  function parseYouTubeJson3(rawText) {
    const data = JSON.parse(rawText);
    const events = Array.isArray(data?.events) ? data.events : [];
    const cues = [];
    for (const ev of events) {
      if (!Array.isArray(ev?.segs) || !Number.isFinite(ev?.tStartMs)) continue;
      const joined = ev.segs.map(s => (typeof s?.utf8 === "string" ? s.utf8 : "")).join("");
      const text = normalizeText(joined);
      if (!text) continue;
      const start = ev.tStartMs / 1000;
      const durMs = Number(ev.dDurationMs);
      const end = Number.isFinite(durMs) && durMs > 0 ? (ev.tStartMs + durMs) / 1000 : start + 3.5;
      cues.push({ start, end, text });
    }
    return finalizeCues(cues);
  }

  function parseYouTubeTimedText(rawText, url = "") {
    const trimmed = String(rawText || "").trim();
    if (!trimmed) return { cues: [], isTranslated: false, lang: "" };
    let isTranslated = false;
    let lang = "";
    try {
      const parsed = new URL(url, "https://www.youtube.com");
      const tlang = parsed.searchParams.get("tlang") || "";
      isTranslated = Boolean(tlang);
      lang = tlang || parsed.searchParams.get("lang") || "";
    } catch {
      // ignore malformed URL
    }
    let cues = [];
    if (trimmed.startsWith("{")) {
      try {
        cues = parseYouTubeJson3(trimmed);
      } catch {
        cues = [];
      }
    } else if (/^WEBVTT\b/i.test(trimmed)) {
      cues = parseWebVtt(trimmed);
    } else if (trimmed.startsWith("<")) {
      cues = parseYouTubeXml(trimmed);
    }
    return { cues, isTranslated, lang };
  }

  function parseBilibiliSubtitle(rawText) {
    const trimmed = String(rawText || "").trim();
    if (!trimmed) return [];
    if (/^WEBVTT\b/i.test(trimmed)) return parseWebVtt(trimmed);
    if (!trimmed.startsWith("{") && !trimmed.startsWith("[")) return [];
    try {
      const data = JSON.parse(trimmed);
      const list = Array.isArray(data?.body)
        ? data.body
        : Array.isArray(data?.data?.body)
          ? data.data.body
          : Array.isArray(data)
            ? data
            : [];
      const cues = [];
      for (const item of list) {
        if (!item) continue;
        const start = Number(item.from);
        const end = Number(item.to);
        const text = typeof item.content === "string" ? item.content : "";
        if (Number.isFinite(start) && text.trim()) {
          cues.push({ start, end: Number.isFinite(end) && end > start ? end : start + 3.0, text });
        }
      }
      return finalizeCues(cues);
    } catch {
      return [];
    }
  }

  // Binary search for active cues at `timeSec` (supports up to 2 overlapping rolling cues).
  function lookupCueLines(cues, timeSec) {
    if (!Array.isArray(cues) || !cues.length || !Number.isFinite(timeSec)) return [];
    const t = timeSec + 0.04;
    let lo = 0;
    let hi = cues.length - 1;
    let idx = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (cues[mid].start <= t) {
        idx = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    if (idx < 0) return [];
    const hits = [];
    const floor = Math.max(0, idx - 6);
    for (let i = floor; i <= idx; i++) {
      const cue = cues[i];
      if (cue.start <= t && timeSec <= cue.end + 0.08) {
        hits.push(cue);
      }
    }
    if (!hits.length) return [];
    // Keep at most the 2 most recent active lines (chronological order), deduplicated.
    const lines = [];
    for (const cue of hits.slice(-2)) {
      for (const part of cue.text.split("\n")) {
        const clean = normalizeLine(part);
        if (clean && lines[lines.length - 1] !== clean) lines.push(clean);
      }
    }
    return lines.slice(-2);
  }

  function resolveDualLines(primaryCues, secondaryCues, timeSec) {
    const primaryLines = lookupCueLines(primaryCues, timeSec);
    const secondaryLines = lookupCueLines(secondaryCues, timeSec);
    if (primaryLines.length && secondaryLines.length) {
      const text = primaryLines.join(" ");
      const secondary = secondaryLines.join(" ");
      return {
        text,
        secondary: secondary === text ? "" : secondary,
      };
    }
    if (primaryLines.length) {
      const [first = "", ...rest] = primaryLines;
      return { text: first, secondary: rest.join(" ") };
    }
    if (secondaryLines.length) {
      const [first = "", ...rest] = secondaryLines;
      return { text: first, secondary: rest.join(" ") };
    }
    return { text: "", secondary: "" };
  }

  const api = {
    normalizeText,
    normalizeLine,
    parseYouTubeTimedText,
    parseBilibiliSubtitle,
    parseWebVtt,
    lookupCueLines,
    resolveDualLines,
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = api;
  } else {
    globalThis.__xzTimeline = api;
  }
})();
