/**
 * XzIsland Native — 极简 HTTPS 短信中继模板（Cloudflare Workers）
 *
 * 用途：
 *   当手机开启全局代理且离开家庭 Wi-Fi / 蓝牙范围（例如切换到 5G 流量）时，
 *   手机伴侣 App 可将短信 POST 到您自己部署的 Worker，电脑端 XzIsland 每隔几秒通过
 *   GET /v1/pull 拉取并立刻销毁，避免依赖第三方中转平台。
 *
 * 部署步骤（免费额度足够个人全年使用）：
 *   1. 在 Cloudflare Dashboard -> Workers & Pages -> Create Worker；
 *   2. 粘贴本文件内容并部署；
 *   3. 创建一个 KV Namespace（例如 XZISLAND_QUEUE），在 Worker Settings -> Bindings
 *      中绑定变量名为 `QUEUE`；
 *   4. 在 Worker Settings -> Variables and Secrets 中新增 Secret：
 *      变量名 `XZISLAND_TOKEN`，值填入电脑端 XzIsland 设置中心里的「局域网短信安全令牌」；
 *   5. 在电脑端 XzIsland 设置 -> 通知与接力 -> 可选 HTTPS 中继中填入您的 Worker 网址
 *      （例如 https://xz-relay.yourname.workers.dev）并点击「测试中继连接」。
 */

const MAX_BODY_BYTES = 16 * 1024;
const MAX_QUEUE_ITEMS = 30;
const ITEM_TTL_SECONDS = 300; // 单条消息 5 分钟后自动过期清理
const QUEUE_KEY = "pending_sms_v1";

function constantTimeEqual(a, b) {
  if (typeof a !== "string" || typeof b !== "string") return false;
  const enc = new TextEncoder();
  const ba = enc.encode(a);
  const bb = enc.encode(b);
  if (ba.length !== bb.length || ba.length === 0) return false;
  let diff = 0;
  for (let i = 0; i < ba.length; i++) {
    diff |= ba[i] ^ bb[i];
  }
  return diff === 0;
}

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Cache-Control": "no-store",
    },
  });
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const expectedToken = env.XZISLAND_TOKEN || "";
    const providedToken = request.headers.get("X-XzIsland-Token") || "";

    if (!expectedToken) {
      return jsonResponse({ error: "server_token_not_configured" }, 500);
    }
    if (!constantTimeEqual(providedToken, expectedToken)) {
      return jsonResponse({ error: "invalid_token" }, 401);
    }

    // 1. 连通性探测（供 PC 设置中心与安卓 App 测试按钮调用）
    if (request.method === "GET" && (url.pathname === "/" || url.pathname === "/v1/health")) {
      return jsonResponse({ ok: true, service: "xzisland-relay", version: 1 });
    }

    // 2. 手机端投递短信：POST /v1/sms
    if (request.method === "POST" && url.pathname === "/v1/sms") {
      const raw = await request.text();
      if (raw.length > MAX_BODY_BYTES) {
        return jsonResponse({ error: "payload_too_large" }, 413);
      }

      let parsed;
      try {
        parsed = JSON.parse(raw);
      } catch {
        return jsonResponse({ error: "invalid_json" }, 400);
      }

      const sender = String(parsed.sender || parsed.from || "短信").trim().slice(0, 120);
      const body = String(parsed.body || parsed.content || parsed.text || "").trim().slice(0, 2000);
      if (!body) {
        return jsonResponse({ error: "empty_body" }, 400);
      }

      const now = Date.now();
      const existing = (await env.QUEUE.get(QUEUE_KEY, "json")) || [];
      const fresh = existing
        .filter((item) => now - (item.timestamp_ms || 0) < ITEM_TTL_SECONDS * 1000)
        .slice(-(MAX_QUEUE_ITEMS - 1));

      fresh.push({
        sender,
        body,
        timestamp_ms: Number(parsed.timestamp_ms) || now,
      });

      await env.QUEUE.put(QUEUE_KEY, JSON.stringify(fresh), {
        expirationTtl: ITEM_TTL_SECONDS,
      });

      return jsonResponse({ ok: true, queued: fresh.length });
    }

    // 3. 电脑端拉取并清空队列：GET /v1/pull
    if (request.method === "GET" && url.pathname === "/v1/pull") {
      const items = (await env.QUEUE.get(QUEUE_KEY, "json")) || [];
      if (items.length > 0) {
        await env.QUEUE.delete(QUEUE_KEY);
      }
      return jsonResponse({ ok: true, items });
    }

    return jsonResponse({ error: "not_found" }, 404);
  },
};
