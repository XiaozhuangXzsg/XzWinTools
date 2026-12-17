const defaults = { enabled: true, hidePageCaptions: false, dualLine: true, port: 37925, token: "" };
const local = chrome.storage.local;
const session = chrome.storage.session;
const read = () => local.get(defaults);
const publicSettings = ({ enabled, hidePageCaptions, dualLine, port, token }) =>
  ({ enabled, hidePageCaptions, dualLine, port, hasToken: Boolean(token) });

function validPort(value) {
  const port = Number(value);
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw Error("invalid_port");
  return port;
}

async function bridge(settings, path, payload) {
  const headers = {};
  if (path !== "pair" && settings.token) headers["X-XzIsland-Token"] = settings.token;
  if (payload) headers["Content-Type"] = "application/json";
  const response = await fetch(`http://127.0.0.1:${validPort(settings.port)}/${path}`, {
    method: path === "status" ? "GET" : "POST",
    headers, body: payload && JSON.stringify(payload),
    redirect: "error", cache: "no-store", signal: AbortSignal.timeout(1800)
  });
  if (response.status === 204 && path === "cc") return;
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw Error(data.error || "bridge_error");
  return data;
}

// Serialize ownership changes and clears. Session storage survives worker suspension.
let queue = Promise.resolve();
function enqueue(task) {
  const result = queue.then(task);
  queue = result.catch(() => {});
  return result;
}

async function clearOwner(settings, tabId) {
  const { owner } = await session.get("owner");
  if (!owner || (tabId != null && owner.id !== tabId)) return;
  await session.remove("owner");
  if (settings.enabled && settings.token) {
    await bridge(settings, "cc", { source: owner.source, active: false }).catch(() => {});
  }
}

async function update(message, tab) {
  const settings = await read();
  if (!settings.enabled || !settings.token) return;
  const { source, active, text, secondary, mode } = message.payload;
  if (!active) return clearOwner(settings, tab.id);
  const { owner } = await session.get("owner");
  const priority = (message.playing ? 2 : 0) + (tab.active ? 1 : 0);
  if (owner && owner.id !== tab.id && Date.now() - owner.time < 4500 && priority <= owner.priority) return;
  const body = { source, active, text, secondary: settings.dualLine ? secondary : "" };
  if (mode === "timeline" || mode === "dom") body.mode = mode;
  await bridge(settings, "cc", body);
  await session.set({ owner: { id: tab.id, source, priority, time: Date.now() } });
}

async function save(old, changes) {
  const next = { ...old, ...changes };
  if (!next.enabled || next.port !== old.port || next.token !== old.token) await clearOwner(old);
  await local.set(next);
  const settings = publicSettings(next);
  // Without "tabs" permission URLs are private. Only injected companion scripts receive this.
  for (const tab of await chrome.tabs.query({})) {
    if (tab.id != null) chrome.tabs.sendMessage(tab.id, { type: "SETTINGS", settings }).catch(() => {});
  }
  return { ok: true, settings };
}

async function configure(message) {
  const old = await read();
  if (message.type === "AUTO_PAIR") {
    const port = validPort(message.port ?? old.port);
    const data = await bridge({ port }, "pair");
    if (!/^[a-f0-9]{32}$/i.test(data.token) || data.port !== port) throw Error("invalid_pair");
    return save(old, { port, token: data.token, hidePageCaptions: !!data.hide_page_captions });
  }
  const changes = {};
  const input = message.settings;
  for (const key of ["enabled", "hidePageCaptions", "dualLine"]) {
    if (typeof input[key] === "boolean") changes[key] = input[key];
  }
  if ("port" in input) changes.port = validPort(input.port);
  if ("token" in input) {
    changes.token = input.token.trim();
    if (changes.token && !/^[a-f0-9]{32}$/i.test(changes.token)) throw Error("invalid_token");
  }
  return save(old, changes);
}

async function handle(message, sender) {
  if (message.type === "GET_SETTINGS") return { settings: publicSettings(await read()) };
  if (message.type === "CC_UPDATE" && sender.tab) {
    await enqueue(() => update(message, sender.tab));
    return { ok: true };
  }
  if (message.type === "TIMELINE_STATUS" && sender.tab) {
    await session.set({
      timeline: {
        tabId: sender.tab.id,
        count: Number(message.count) || 0,
        dual: Boolean(message.dual),
        time: Date.now(),
      },
    });
    return { ok: true };
  }
  if (sender.url !== chrome.runtime.getURL("popup.html")) throw Error("invalid_sender");
  if (message.type === "GET_STATUS") {
    const stored = await read();
    const settings = publicSettings(stored);
    const status = await bridge(stored, "status").catch(() => null);
    const { timeline } = await session.get("timeline");
    return { ok: !!status?.ok, status, settings, timeline: timeline || null };
  }
  if (["AUTO_PAIR", "SAVE_SETTINGS"].includes(message.type)) return enqueue(() => configure(message));
  throw Error("unknown_message");
}

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  handle(message, sender).then(reply, error => reply({ ok: false, error: error.message }));
  return true;
});
chrome.tabs.onRemoved.addListener(id => {
  enqueue(async () => clearOwner(await read(), id));
});
