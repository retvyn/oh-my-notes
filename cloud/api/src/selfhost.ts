import { P, type NewKey, type PairCode, type PairSignIn, type ServerInfo, type SignedIn } from "../../shared/api";
import { newSession } from "./auth";
import { isDoBucket } from "./blobs";
import type { Env } from "./env";
import { body, fail, newId, now, sha256hex } from "./http";
import { clientIp, limitSignIn } from "./limiter";
import { MIGRATIONS } from "./migrations.gen";

export const OWNER = "u_owner";
export const MIN_KEY = 16;
const PAIR_MINUTES = 10;
export const DEFAULT_QUOTA = { do: 4 * 1024 ** 3, r2: 9 * 1024 ** 3 };

export const selfhost = (env: Env) => env.MODE === "selfhost";

export const newKey = () => `qk_${newId("")}${newId("")}`.slice(0, 55);

const migrated = new WeakSet<D1Database>();

export async function migrate(env: Env): Promise<void> {
  if (migrated.has(env.DB)) return;
  await run(env);
  migrated.add(env.DB);
}

export function statements(sql: string): string[] {
  return sql.split("\n").map((l) => l.replace(/--.*$/, "")).join("\n").split(/;\s*(?:\n|$)/).map((s) => s.trim()).filter(Boolean);
}

async function applied(env: Env): Promise<Set<string>> {
  const read = async () => new Set((await env.DB.prepare("SELECT name FROM d1_migrations").all<{ name: string }>()).results.map((r) => r.name));
  try { return await read(); } catch {
    await env.DB.prepare("CREATE TABLE IF NOT EXISTS d1_migrations (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE, applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP)").run();
    return read();
  }
}

async function run(env: Env) {
  let prev = -1, stalled = 0;
  for (;;) {
    const done = await applied(env);
    const todo = MIGRATIONS.filter((m) => !done.has(m.name));
    if (!todo.length) return;
    if (done.size > prev) { prev = done.size; stalled = 0; }
    try {
      for (const m of todo) await env.DB.batch([...statements(m.sql).map((s) => env.DB.prepare(s)), env.DB.prepare("INSERT INTO d1_migrations (name) VALUES (?)").bind(m.name)]);
      return;
    } catch (e) {
      const after = (await applied(env).catch(() => null))?.size ?? done.size;
      if (after > done.size) { prev = after; stalled = 0; continue; }
      if (++stalled >= 2) throw e;
    }
  }
}

async function setting(env: Env, k: string): Promise<string | null> {
  return (await env.DB.prepare("SELECT v FROM selfhost WHERE k = ?").bind(k).first<{ v: string }>())?.v ?? null;
}

export async function keyState(env: Env): Promise<{ hash: string | null; state: ServerInfo["key"] }> {
  const hash = await setting(env, "key_hash").catch((e) => { if (/no such table/i.test(String(e))) return null; throw e; });
  if (hash) return { hash, state: "set" };
  const k = env.OH_MY_NOTES_KEY?.trim() || env.OH_MY_NOTE_KEY?.trim();
  if (!k) return { hash: null, state: "missing" };
  if (k.length < MIN_KEY) return { hash: null, state: "weak" };
  return { hash: await sha256hex(k), state: "set" };
}

function same(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let d = 0;
  for (let i = 0; i < a.length; i++) d |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return d === 0;
}

export async function setKey(env: Env, key: string, by: string) {
  const t = now();
  await env.DB.batch([
    env.DB.prepare("INSERT OR REPLACE INTO selfhost (k, v) VALUES ('key_hash', ?)").bind(await sha256hex(key)),
    env.DB.prepare("INSERT OR REPLACE INTO selfhost (k, v) VALUES ('key_set_at', ?)").bind(String(t)),
    env.DB.prepare("INSERT INTO audit (user_id, kind, detail, time) VALUES (?, 'key', ?, ?)").bind(OWNER, by, t),
  ]);
}

async function owner(env: Env) {
  let u = await env.DB.prepare("SELECT id, email, name, picture, plan FROM users WHERE id = ?").bind(OWNER).first<any>();
  if (!u) {
    await env.DB.prepare("INSERT OR IGNORE INTO users (id, email, name, picture, plan, quota_bytes, created_at) VALUES (?, '', 'Oh My Notes', NULL, 'self', ?, ?)").bind(OWNER, quota(env), now()).run();
    u = await env.DB.prepare("SELECT id, email, name, picture, plan FROM users WHERE id = ?").bind(OWNER).first<any>();
  }
  return u as { id: string; email: string; name: string; picture: string | null; plan: string };
}

export function storage(env: Env): ServerInfo["storage"] { return !env.OBJECTS || isDoBucket(env.OBJECTS) ? "do" : "r2"; }

export function quota(env: Env): number {
  const q = Number(env.QUOTA_BYTES);
  return Number.isSafeInteger(q) && q > 0 ? q : DEFAULT_QUOTA[storage(env)];
}

export async function pair(env: Env, req: Request): Promise<SignedIn> {
  const ip = clientIp(req);
  await limitSignIn(env, ip);
  const b = await body<PairSignIn>(req);
  const secret = typeof b?.secret === "string" ? b.secret.trim() : "";
  if (!secret || secret.length > 200) fail("bad_request", "secret");
  const app = req.headers.get(P.headers.app) ?? "";
  if (secret.startsWith("qp_")) {
    const hash = await sha256hex(secret), t = now();
    const r = await env.DB.prepare("UPDATE pair_codes SET used_at = ? WHERE hash = ? AND used_at IS NULL AND expires_at > ?").bind(t, hash, t).run();
    if (r.meta.changes !== 1) fail("unauthorized", "this pairing code was used already or has expired; make a new one on a device that's connected");
    return newSession(env, await owner(env), b, app, ip, " pair");
  }
  const k = await keyState(env);
  if (k.state === "weak") fail("forbidden", `the server's key (OH_MY_NOTES_KEY) is shorter than ${MIN_KEY} characters; set a longer one in Cloudflare and try again`);
  if (!k.hash) fail("forbidden", "the server has no key yet: set OH_MY_NOTES_KEY in Cloudflare (Workers › ohmynotes-sync › Settings › Variables and Secrets)");
  if (!same(await sha256hex(secret), k.hash!)) fail("unauthorized", "that isn't this server's key");
  return newSession(env, await owner(env), b, app, ip, " key");
}

export async function pairCode(env: Env, base: string, session: string): Promise<PairCode> {
  const code = `qp_${newId("")}`, t = now(), expires = t + PAIR_MINUTES * 60_000;
  await env.DB.batch([
    env.DB.prepare("DELETE FROM pair_codes WHERE expires_at < ?").bind(t - 86_400_000),
    env.DB.prepare("INSERT INTO pair_codes (hash, created_at, expires_at, by_session) VALUES (?, ?, ?, ?)").bind(await sha256hex(code), t, expires, session.slice(0, 16)),
  ]);
  return { code, link: `${base}/pair#${code}`, expires };
}

export async function rotate(env: Env, base: string): Promise<NewKey> {
  const key = newKey();
  await setKey(env, key, "rotated");
  return { key, link: `${base}/pair#${key}` };
}

export async function info(env: Env): Promise<ServerInfo> {
  return { version: env.SERVER_VERSION ?? "dev", storage: storage(env), region: env.LOCATION_HINT || "auto", key: (await keyState(env)).state, quota: quota(env) };
}

let lastDue = 0;
export function lazyDue(env: Env, ctx: ExecutionContext, due: (env: Env) => Promise<void>) {
  const t = now();
  if (t - lastDue < 3_600_000) return;
  lastDue = t;
  ctx.waitUntil(due(env).catch((e) => console.error("due", e)));
}

export function allowedOrigin(env: Env, req: Request): string | null {
  const o = req.headers.get("Origin");
  if (!o) return null;
  const list = (env.ALLOWED_ORIGINS ?? "").split(",").map((s) => s.trim().replace(/\/$/, "")).filter(Boolean);
  return list.includes(o) ? o : null;
}

const CORS_HEADERS = "Authorization, Content-Type, Idempotency-Key, Oh-My-Note-Protocol, Oh-My-Note-App, Oh-My-Note-Object, Oh-My-Note-Device";

export function preflight(env: Env, req: Request): Response {
  const o = allowedOrigin(env, req);
  if (!o) return new Response(null, { status: 403 });
  return new Response(null, { status: 204, headers: { "Access-Control-Allow-Origin": o, "Access-Control-Allow-Methods": "GET, POST, PUT, PATCH, DELETE", "Access-Control-Allow-Headers": CORS_HEADERS, "Access-Control-Max-Age": "86400", Vary: "Origin" } });
}

export function withCors(env: Env, req: Request, r: Response): Response {
  const o = allowedOrigin(env, req);
  if (!o || r.status === 101) return r;
  const h = new Headers(r.headers);
  h.set("Access-Control-Allow-Origin", o);
  h.set("Access-Control-Expose-Headers", "Oh-My-Note-Object, Retry-After");
  h.append("Vary", "Origin");
  return new Response(r.body, { status: r.status, statusText: r.statusText, headers: h });
}

const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

const zh = (req: Request) => /^zh/i.test((req.headers.get("Accept-Language") ?? "").trim());
const tr = (req: Request, z: string, e: string) => zh(req) ? z : e;

function page(req: Request, title: string, inner: string, status = 200, script = ""): Response {
  const nonce = script ? crypto.randomUUID().replace(/-/g, "") : "";
  const html = `<!doctype html><html lang="${zh(req) ? "zh-CN" : "en"}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${esc(title)}</title>
<style>body{font:15px/1.6 -apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC",system-ui,sans-serif;max-width:560px;margin:56px auto;padding:0 20px;color:#1f2329;background:#fff}h1{font-size:22px;margin:0 0 6px}p{margin:10px 0}.muted{color:#646a73}code{font:13px ui-monospace,Menlo,monospace;background:#f2f3f5;padding:1px 5px;border-radius:4px}.link{display:block;user-select:all;word-break:break-all;padding:10px 12px;margin:12px 0}dl{display:grid;grid-template-columns:auto 1fr;gap:4px 16px;margin:18px 0}dt{color:#646a73}dd{margin:0}.bad{color:#d83931}.btn{display:inline-block;font:inherit;font-weight:600;color:#fff;background:#1f2329;border:0;border-radius:8px;padding:10px 18px;text-decoration:none;cursor:pointer}input{font:13px ui-monospace,Menlo,monospace;width:100%;box-sizing:border-box;padding:8px 10px;border:1px solid #d0d3d6;border-radius:6px;margin:6px 0 10px}ol{padding-left:20px}@media(prefers-color-scheme:dark){body{background:#1b1b1f;color:#e6e6e6}.muted,dt{color:#9a9ca3}code{background:#2a2b30}.btn{background:#e6e6e6;color:#1b1b1f}input{background:#2a2b30;color:#e6e6e6;border-color:#3a3b40}}</style></head><body>${inner}${script ? `<script nonce="${nonce}">${script}</script>` : ""}</body></html>`;
  return new Response(html, { status, headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store", "Content-Security-Policy": `default-src 'none'; style-src 'unsafe-inline';${script ? ` script-src 'nonce-${nonce}';` : ""} frame-ancestors 'none'; base-uri 'none'; form-action 'self'`, "Referrer-Policy": "no-referrer", "X-Frame-Options": "DENY" } });
}

export const CLAIM_MINUTES = 60;

export function claimOpen(env: Env, t = Date.now()): boolean {
  const at = Date.parse(env.CF_VERSION_METADATA?.timestamp ?? "");
  return Number.isFinite(at) && t - at >= -60_000 && t - at < CLAIM_MINUTES * 60_000;
}

export const appLink = (link: string) => `ohmynotes://open?view=sync&connect=${encodeURIComponent(link)}`;

function linkPage(req: Request, base: string, key: string, fresh: boolean): Response {
  const link = `${base}/pair#${key}`;
  return page(req, tr(req, "连接到 Oh My Notes", "Connect Oh My Notes"), `<h1>${fresh ? tr(req, "服务器设置好了", "Your server is ready") : tr(req, "连接链接", "Connection link")}</h1>
<p>${tr(req, "在装了 Oh My Notes 的电脑上点下面的按钮，Oh My Notes 会问「连接到这台服务器？」，点「连接」。", "On a computer with Oh My Notes, click the button; Oh My Notes asks whether to connect to this server: choose Connect.")}</p>
<p><a class="btn" href="${esc(appLink(link))}">${tr(req, "在 Oh My Notes 中打开", "Open in Oh My Notes")}</a></p>
<p class="muted">${tr(req, "按钮没反应，就复制下面这行，粘贴到 Oh My Notes 的「设置 › 同步 › 自己的服务器 › 连接已有的服务器」：", "If nothing happens, copy this line and paste it in Oh My Notes: Settings › Sync › Your own server › Connect to a server you have.")}</p>
<code class="link">${esc(link)}</code>
<p class="muted">${tr(req, "这个链接就是服务器的钥匙，只用在你自己的设备上。关掉这页后它不会再显示：手机和别的电脑，在已经连上的电脑上点「添加设备」扫码就行。还没装 Oh My Notes？到 <a href=\"https://github.com/retvyn/oh-my-notes\">GitHub</a> 下载。", "This link is the server's key: use it only on your own devices. It isn't shown again once you close this page; to add a phone or another computer, choose Add Device on one that's connected and scan its code. No Oh My Notes yet? Get it at <a href=\"https://github.com/retvyn/oh-my-notes\">GitHub</a>.")}</p>`);
}

export async function home(env: Env, base: string, req: Request): Promise<Response> {
  const s = await info(env);
  const t = (z: string, e: string) => tr(req, z, e);
  const about = `<h1>${t("Oh My Notes 同步服务器", "Oh My Notes sync server")}</h1><p class="muted">${t("这是你自己的 <a href=\"https://github.com/retvyn/oh-my-notes\">Oh My Notes</a> 同步服务，在你的 Cloudflare 账号里。笔记通过它在你的设备之间同步，没有账号要登录。", "Your own sync service for <a href=\"https://github.com/retvyn/oh-my-notes\">Oh My Notes</a>, on your Cloudflare account. Notes sync through here between your devices; there is no account to sign in to.")}</p>`;
  const details = `<dl><dt>${t("地址", "Address")}</dt><dd><code>${esc(base)}</code></dd><dt>${t("版本", "Version")}</dt><dd>${esc(s.version)}</dd><dt>${t("存储", "Storage")}</dt><dd>${s.storage === "r2" ? "R2" : "Durable Objects"}${t("，上限 ", ", up to ")}${(s.quota / 1024 ** 3).toFixed(0)} GB</dd></dl>`;
  if (s.key === "missing" && claimOpen(env)) return page(req, t("设置 Oh My Notes 同步服务器", "Set up your Oh My Notes sync server"), `${about}
<p>${t("部署好了，还差一步：生成服务器的钥匙。点下面的按钮，然后在 Oh My Notes 里连接。", "It's deployed; one step left: make the server's key. Click the button, then connect in Oh My Notes.")}</p>
<form method="post" action="/setup"><button class="btn" type="submit">${t("设置这台服务器", "Set up this server")}</button></form>
<p class="muted">${t(`部署后 ${CLAIM_MINUTES} 分钟内、第一个点这个按钮的人拿到钥匙，所以现在就点。`, `The first person to click this within ${CLAIM_MINUTES} minutes of the deploy gets the key, so do it now.`)}</p>${details}`);
  if (s.key === "missing") return page(req, t("Oh My Notes 同步服务器", "Oh My Notes sync server"), `${about}
<p class="bad">${t("这台服务器还没有钥匙，网页设置的时间（部署后一小时）已经过了。", "This server has no key yet, and the time to set it up here (an hour after the deploy) has passed.")}</p>
<ol><li>${t("在 Cloudflare 打开「Workers 和 Pages › ohmynotes-sync › 设置 › 变量和机密」，添加一个机密 <code>OH_MY_NOTES_KEY</code>，值是任意 16 位以上的字符串，保存。", "In Cloudflare, open Workers & Pages › ohmynotes-sync › Settings › Variables and Secrets, add a secret <code>OH_MY_NOTES_KEY</code> with any 16 or more characters, and save.")}</li><li>${t("回到这页，在下面填同一个值。", "Come back here and enter the same value below.")}</li></ol>${keyForm(req)}${details}`);
  if (s.key === "weak") return page(req, t("Oh My Notes 同步服务器", "Oh My Notes sync server"), `${about}<p class="bad">${t(`机密 OH_MY_NOTES_KEY 太短，至少要 ${MIN_KEY} 个字符：在 Cloudflare 里改长一点再回来。`, `The secret OH_MY_NOTES_KEY is too short (${MIN_KEY}+ characters): make it longer in Cloudflare, then come back.`)}</p>${details}`);
  return page(req, t("Oh My Notes 同步服务器", "Oh My Notes sync server"), `${about}
<p><b>${t("连接设备：", "Connect a device:")}</b>${t("在已经连上的设备上点「设置 › 同步 › 添加设备」，扫码或者复制链接。部署时自己设了 OH_MY_NOTES_KEY 的，在下面填它，得到连接链接。", "on a device that's connected, choose Settings › Sync › Add Device and scan its code or copy its link. If you set OH_MY_NOTES_KEY when deploying, enter it below for a connection link.")}</p>${keyForm(req)}${details}
<p class="muted">${t(`没有已连接的设备、链接也没存？在电脑上的 Oh My Notes 里打开「设置 › 同步 › 自己的服务器」，粘贴这个地址（<code>${esc(base)}</code>），点「用 Cloudflare 找回…」：用部署它的 Cloudflare 账号生成一把新钥匙并连上。也可以在 Cloudflare 里设一个新的 OH_MY_NOTES_KEY，并在 D1 数据库 ohmynotes-sync 上执行 <code>DELETE FROM selfhost WHERE k = 'key_hash'</code>。`, `No device connected and no link kept? In Oh My Notes on a computer, open Settings › Sync › Your own server, paste this address (<code>${esc(base)}</code>) and choose Find with Cloudflare…: a new key is made with the Cloudflare account it runs on, and the computer connects. Or set a new OH_MY_NOTES_KEY in Cloudflare and run <code>DELETE FROM selfhost WHERE k = 'key_hash'</code> on the D1 database ohmynotes-sync.`)}</p>`);
}

function keyForm(req: Request): string {
  return `<form method="post" action="/link"><input name="key" type="password" autocomplete="off" placeholder="OH_MY_NOTES_KEY" required minlength="${MIN_KEY}" maxlength="200"><button class="btn" type="submit">${tr(req, "得到连接链接", "Get the connection link")}</button></form>`;
}

export async function claim(env: Env, base: string, req: Request): Promise<Response> {
  await limitSignIn(env, clientIp(req));
  const t = (z: string, e: string) => tr(req, z, e);
  if ((await keyState(env)).state !== "missing" || !claimOpen(env)) return page(req, t("已经设置过了", "Already set up"), `<h1>${t("已经设置过了", "This server is set up already")}</h1><p>${t("钥匙已经生成过（或者网页设置的时间已过）。在已经连上的设备上点「添加设备」连接别的设备。", "Its key was made already (or the time to set it up here has passed). Choose Add Device on a connected device to connect another.")}</p><p><a href="/">${t("返回", "Back")}</a></p>`, 409);
  const key = newKey(), at = now();
  const r = await env.DB.prepare("INSERT OR IGNORE INTO selfhost (k, v) VALUES ('key_hash', ?)").bind(await sha256hex(key)).run();
  if (r.meta.changes !== 1) return page(req, t("已经设置过了", "Already set up"), `<h1>${t("已经设置过了", "This server is set up already")}</h1><p><a href="/">${t("返回", "Back")}</a></p>`, 409);
  await env.DB.batch([
    env.DB.prepare("INSERT OR REPLACE INTO selfhost (k, v) VALUES ('key_set_at', ?)").bind(String(at)),
    env.DB.prepare("INSERT INTO audit (user_id, kind, detail, time) VALUES (?, 'key', 'set up on its page', ?)").bind(OWNER, at),
  ]);
  return linkPage(req, base, key, true);
}

export async function linkFor(env: Env, base: string, req: Request): Promise<Response> {
  await limitSignIn(env, clientIp(req));
  const key = String((await req.formData().catch(() => null))?.get("key") ?? "").trim();
  const k = await keyState(env);
  if (!key || key.length > 200 || !k.hash || !same(await sha256hex(key), k.hash)) return page(req, tr(req, "不对", "Not the key"), `<h1>${tr(req, "不是这台服务器的钥匙", "That isn't this server's key")}</h1><p><a href="/">${tr(req, "返回", "Back")}</a></p>`, 401);
  return linkPage(req, base, key, false);
}

export function pairPage(req: Request): Response {
  const script = `var h=location.hash;if(/^#q[kp]_[a-z2-7]+$/.test(h)){var a=document.getElementById("open");a.href="ohmynotes://open?view=sync&connect="+encodeURIComponent(location.origin+"/pair"+h);a.parentNode.hidden=false;document.getElementById("copy").hidden=true}`;
  return page(req, tr(req, "连接到 Oh My Notes", "Connect to Oh My Notes"), `<h1>${tr(req, "在 Oh My Notes 中打开这个链接", "Open this link in Oh My Notes")}</h1>
<p hidden><a class="btn" id="open" href="#">${tr(req, "在 Oh My Notes 中打开", "Open in Oh My Notes")}</a></p>
<p class="muted">${tr(req, "Oh My Notes 会问「连接到这台服务器？」，点「连接」。还没装 Oh My Notes？到 <a href=\"https://github.com/retvyn/oh-my-notes\">GitHub</a> 下载。", "Oh My Notes asks whether to connect to this server: choose Connect. No Oh My Notes yet? Get it at <a href=\"https://github.com/retvyn/oh-my-notes\">GitHub</a>.")}</p>
<p id="copy">${tr(req, "这是把设备连接到 Oh My Notes 同步服务器的链接。复制这一页的完整地址（连同 # 后面的部分），粘贴到 Oh My Notes 的「设置 › 同步 › 自己的服务器 › 连接已有的服务器」。", "This is a link to connect a device to an Oh My Notes sync server. Copy this page's address (all of it, with the part after #) and paste it in Oh My Notes: Settings › Sync › Your own server › Connect to a server you have.")}</p>`, 200, script);
}
