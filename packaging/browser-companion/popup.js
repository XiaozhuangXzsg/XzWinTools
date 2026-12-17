const byId = id => document.getElementById(id);
const toggles = ["enabled", "hidePageCaptions", "dualLine"];
const guide = "请在 XzIsland 设置中开启 CC 字幕配对窗口，并在 60 秒内点击上方按钮。";
const offline = "请启动 XzIsland，启用 CC 字幕桥接，并核对本机端口。";
const channels = {
  extension: "浏览器扩展",
  extension_timeline: "后台时间轴",
  uia: "浏览器 UIA",
  live_captions: "实时字幕",
};
const errors = {
  pairing_closed: guide, invalid_origin: "请从浏览器扩展弹窗发起配对。",
  invalid_port: "请输入 1 至 65535 之间的端口。", invalid_token: "请输入 32 位十六进制令牌。",
  invalid_pair: "配对响应无效，请核对端口和 XzIsland 版本。"
};
let busy = false;
let revision = 0;

async function refresh(note = "") {
  const current = ++revision;
  const { settings, status, timeline } = await chrome.runtime.sendMessage({ type: "GET_STATUS" });
  if (current !== revision || !settings) return;
  for (const key of toggles) byId(key).checked = settings[key];
  if (!byId("port").value) byId("port").value = settings.port;
  const ready = status?.paired && settings.enabled;
  byId("status").dataset.ready = String(!!ready);
  byId("status").textContent = !status?.ok ? "未连接到 XzIsland"
    : !settings.enabled ? "同步已暂停"
    : !status.paired ? (settings.hasToken ? "令牌不匹配" : "等待配对")
    : status.active ? `正在同步 · ${status.source}` : "已配对，等待字幕";
  byId("badge").textContent = status?.active ? channels[status.channel] || "本机" : "待机";
  const timelineReady = timeline && timeline.count > 0 && Date.now() - timeline.time < 3600000;
  const readyHint = timelineReady
    ? `后台时间轴已就绪（${timeline.count} 句${timeline.dual ? " · 双语" : ""}），最小化或切换标签页均可继续同步。`
    : "在 YouTube 或哔哩哔哩打开视频并开启字幕，即可同步（支持最小化与切标签后台模式）。";
  byId("hint").textContent = note || (!status?.ok ? offline
    : status.pairing_open ? `配对窗口已开启，剩余 ${status.pairing_remaining_sec} 秒。`
    : !status.paired ? guide
    : !settings.enabled ? "重新启用同步后，网页字幕将按你的设置显示。"
    : readyHint);
}

async function change(message) {
  busy = true;
  revision++;
  const controls = document.querySelectorAll("button, input");
  controls.forEach(control => control.disabled = true);
  try {
    const result = await chrome.runtime.sendMessage(message);
    if (result.ok) byId("token").value = "";
    await refresh(result.ok ? (message.type === "AUTO_PAIR" ? "配对成功，已保存到本机。" : "")
      : errors[result.error] || offline);
  } catch {
    byId("hint").textContent = "扩展连接已断开，请重新打开弹窗。";
  } finally {
    busy = false;
    controls.forEach(control => control.disabled = false);
  }
}

byId("pair").onclick = () => change({ type: "AUTO_PAIR", port: byId("port").value || undefined });
for (const key of toggles) {
  byId(key).onchange = event => change({ type: "SAVE_SETTINGS", settings: { [key]: event.target.checked } });
}
document.querySelector("form").onsubmit = event => {
  event.preventDefault();
  const settings = { port: byId("port").value };
  if (byId("token").value) settings.token = byId("token").value;
  change({ type: "SAVE_SETTINGS", settings });
};
refresh();
setInterval(() => { if (!busy) refresh(); }, 2200);
