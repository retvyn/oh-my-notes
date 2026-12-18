import { SELF, runDurableObjectAlarm, runInDurableObject } from "cloudflare:test";
import { P } from "../shared/api";
import { describe, expect, it } from "vitest";
import api from "../api/src/index";
import { E, call, eventually, newLibrary, put, signIn } from "./helpers";

const SECRET = "s".repeat(40);

const ctx = () => ({ waitUntil() {}, passThroughOnException() {}, props: {} }) as unknown as ExecutionContext;
const signInAs = (env: any, token: string) => api.fetch(new Request("https://api.test/v1/auth/google", { method: "POST", headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json" }, body: JSON.stringify({ id_token: token, platform: "cli" }) }), env, ctx());

describe("security review", () => {
  it("has none of a self-hosted server's ways in on Oh My Notes' own service", async () => {
    const st = (await (await call(null, "GET", "/v1/status")).json()) as any;
    expect(st.mode).toBeUndefined();
    expect(st.server).toBeUndefined();
    const pair = await call(null, "POST", "/v1/auth/pair", { secret: "qk_test_key_for_the_tests_only_000000", device_id: "d", device_name: "Mac", platform: "macos" });
    expect(pair.status).toBe(401);
    const token = await signIn("not-self@example.com");
    for (const path of ["/v1/pair", "/v1/selfhost/key"]) expect((await call(token, "POST", path)).status).toBe(404);
    for (const path of ["/", "/pair"]) expect((await SELF.fetch(`https://api.test${path}`)).headers.get("Content-Type") ?? "").not.toContain("text/html");
    const pre = await SELF.fetch("https://api.test/v1/status", { method: "OPTIONS", headers: { Origin: "https://app.ohmynotes.example", "Access-Control-Request-Method": "GET" } });
    expect(pre.headers.get("Access-Control-Allow-Origin")).toBeNull();
  });

  it("takes the test sign-in only in staging and dev, never in prod or an environment without a name", async () => {
    for (const ENVIRONMENT of ["prod", "", "production", "Staging"]) {
      const r = await signInAs({ ...E, ENVIRONMENT, DEV_AUTH: undefined, TEST_AUTH_SECRET: SECRET, GOOGLE_CLIENT_IDS: "x" }, `test:${SECRET}:t@example.com`);
      expect(r.status, ENVIRONMENT).toBe(401);
    }
    expect((await signInAs({ ...E, ENVIRONMENT: "staging", DEV_AUTH: undefined, TEST_AUTH_SECRET: SECRET }, `test:${SECRET}:t@example.com`)).status).toBe(200);
  });

  it("serves every answer as data: not sniffed, not run as a page under the site's origin", async () => {
    const t = await signIn("headers@example.com");
    const sha = await put(t, "blob", new TextEncoder().encode("<script>alert(1)</script>"));
    for (const r of [await call(t, "GET", `/v1/objects/${sha}`), await call(t, "GET", "/v1/me"), await call(null, "GET", "/v1/status"), await call(t, "GET", "/v1/nowhere")]) {
      expect(r.headers.get("X-Content-Type-Options")).toBe("nosniff");
      expect(r.headers.get("Content-Security-Policy")).toContain("sandbox");
    }
  });

  it("keeps one account out of another's libraries and objects", async () => {
    const a = await signIn("tenant-a@example.com"), b = await signIn("tenant-b@example.com");
    const lib = await newLibrary(a, "A's");
    const sha = await put(a, "blob", new TextEncoder().encode("A's secret"));
    expect((await call(b, "GET", `/v1/objects/${sha}`)).status).toBe(404);
    expect((await call(b, "GET", `/v1/objects/${sha}`, undefined, { "Oh-My-Note-Object": "blob" })).status).toBe(404);
    for (const [m, p] of [["GET", ""], ["GET", "/head"], ["GET", "/log"], ["POST", "/history"], ["PATCH", ""], ["DELETE", ""], ["POST", "/changes"], ["POST", "/restore"], ["GET", "/live"]] as const)
      expect((await call(b, m, `/v1/libraries/${lib}${p}`, m === "GET" || m === "DELETE" ? undefined : { name: "x", from: null, commit: sha, path: "a.md" })).status, `${m} ${p}`).toBe(404);
    expect((await call(b, "POST", `/v1/libraries/${lib}/undelete`)).status).toBe(404);
  });
});

describe("logs", () => {
  it("asks for a file's history with the path in the body, never in the address", async () => {
    const t = await signIn("history-body@example.com");
    const lib = await newLibrary(t, "H");
    const r = await call(t, "POST", `/v1/libraries/${lib}/history`, { path: "工作/周报.xml" });
    expect(r.status).toBe(200);
    expect(await r.json()).toEqual({ versions: [] });
    expect((await call(t, "POST", `/v1/libraries/${lib}/history`, {})).status).toBe(400);
    expect((await call(t, "GET", `/v1/libraries/${lib}/history?path=a.md`)).status).toBe(404);
  });
});

describe("sign-in per address", () => {
  const fromIp = (ip: string, email: string) => SELF.fetch("https://api.test/v1/auth/google", { method: "POST", headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json", "CF-Connecting-IP": ip }, body: JSON.stringify({ id_token: `dev:${email}`, platform: "cli" }) });

  it(`takes ${P.auth_per_ip_per_minute} sign-ins a minute from one address, counting failures, and others go on`, async () => {
    for (let i = 0; i < P.auth_per_ip_per_minute - 1; i++) expect((await fromIp("203.0.113.7", `ip${i}@example.com`)).status, String(i)).toBe(200);
    expect((await api.fetch(new Request("https://api.test/v1/auth/google", { method: "POST", headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json", "CF-Connecting-IP": "203.0.113.7" }, body: JSON.stringify({ id_token: "not a token" }) }), { ...E, GOOGLE_CLIENT_IDS: "test-client" }, ctx())).status).toBe(401);
    const r = await fromIp("203.0.113.7", "one-more@example.com");
    expect(r.status).toBe(429);
    expect(r.headers.get("Retry-After")).toBe("60");
    expect((await fromIp("198.51.100.9", "elsewhere@example.com")).status).toBe(200);
    const row = await E.DB.prepare("SELECT a.ip_hash FROM audit a JOIN users u ON u.id = a.user_id WHERE u.email = 'elsewhere@example.com'").first();
    expect(row.ip_hash).toMatch(/^[0-9a-f]{32}$/);
    expect(JSON.stringify(row)).not.toContain("198.51.100.9");
  });

  it("forgets an address two minutes after its last sign-in", async () => {
    await fromIp("203.0.113.99", "forget@example.com");
    const { ipHash } = await import("../api/src/limiter");
    const stub: DurableObjectStub = E.LIMITER.get(E.LIMITER.idFromName(`sign-in:${await ipHash("203.0.113.99")}`));
    expect(await runInDurableObject(stub, async (_o: unknown, s: DurableObjectState) => (await s.storage.list()).size as number)).toBe(1);
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    expect(await runInDurableObject(stub, async (_o: unknown, s: DurableObjectState) => (await s.storage.list()).size as number)).toBe(0);
  });
});

describe("closed beta", () => {
  const closed = { ...E, SIGNUP: undefined };
  const signUp = (email: string, env: any = closed) => api.fetch(new Request("https://api.test/v1/auth/google", { method: "POST", headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json" }, body: JSON.stringify({ id_token: `dev:${email}`, platform: "macos" }) }), env, ctx());
  const allow = (entry: string) => E.DB.prepare("INSERT OR IGNORE INTO allowlist (entry, note, added_at) VALUES (?, '', ?)").bind(entry, Date.now()).run();

  it("makes an account only for an email or a domain on the list, and says why not in the same words everywhere", async () => {
    let r = await signUp("stranger@example.org");
    expect(r.status).toBe(403);
    expect(await r.json()).toEqual({ error: { code: "closed_beta", message: "Oh My Notes sync is in a closed beta, and this Google account isn't on the list yet." } });
    expect(await E.DB.prepare("SELECT 1 FROM users WHERE email = 'stranger@example.org'").first()).toBeNull();
    await allow("friend@example.org");
    expect((await signUp("Friend@Example.org")).status).toBe(200);
    await allow("@beta.example");
    expect((await signUp("anyone@beta.example")).status).toBe(200);
    expect((await signUp("anyone@notbeta.example")).status).toBe(403);
  });

  it("keeps existing accounts working when they leave the list", async () => {
    await allow("leaving@example.org");
    expect((await signUp("leaving@example.org")).status).toBe(200);
    await E.DB.prepare("DELETE FROM allowlist WHERE entry = 'leaving@example.org'").run();
    expect((await signUp("leaving@example.org")).status).toBe(200);
  });
});

describe("sessions per device", () => {
  const live = async (t: string, lib: string) => {
    const ws = (await call(t, "GET", `/v1/libraries/${lib}/live`, undefined, { Upgrade: "websocket" })).webSocket!;
    const st = { closed: 0, heads: 0 };
    ws.addEventListener("message", () => { st.heads++; });
    ws.addEventListener("close", (e) => { st.closed = e.code; });
    ws.accept();
    await eventually(async () => st.heads, (n) => n > 0);
    return { ws, st };
  };

  it("lists where the account is signed in and signs one device out, closing its live feed", async () => {
    const email = "devices@example.com";
    const mac = await signIn(email), laptop = await signIn(email);
    const lib = await newLibrary(mac);
    const [m, l] = [await live(mac, lib), await live(laptop, lib)];
    const list = (await (await call(mac, "GET", "/v1/sessions")).json() as any).sessions as any[];
    expect(list.length).toBe(2);
    expect(list.filter((s) => s.current).length).toBe(1);
    for (const s of list) { expect(s.id).toMatch(/^[0-9a-f]{16}$/); expect(JSON.stringify(s)).not.toContain("qs_"); }
    const other = list.find((s) => !s.current)!;
    const r = await call(mac, "DELETE", `/v1/sessions/${other.id}`);
    expect(await r.json()).toEqual({ revoked: 1, current: false });
    expect((await call(laptop, "GET", "/v1/me")).status).toBe(401);
    expect((await call(mac, "GET", "/v1/me")).status).toBe(200);
    await eventually(async () => l.st.closed, (c) => c === 4401);
    expect(m.st.closed).toBe(0);
    expect((await call(mac, "DELETE", `/v1/sessions/${other.id}`)).status).toBe(404);
    expect((await call(mac, "DELETE", "/v1/sessions/not-an-id")).status).toBe(404);
    m.ws.close();
  });

  it("signs out the device removed from end-to-end encryption, by its id on the device list", async () => {
    const email = "remove-device@example.com";
    const as = async (device_id: string) => ((await (await call(null, "POST", "/v1/auth/google", { id_token: `dev:${email}`, device_id, device_name: device_id, platform: "macos" })).json()) as any).token as string;
    const mac = await as("mac-0001-aaaa"), pc = await as("pc-0002-bbbb"), pc2 = await as("pc-0002-bbbb"), other = await as("pc-0002-bbbbbb");
    const r = await call(mac, "DELETE", "/v1/sessions?device=pc-0002-bbbb-1a2b3c4d");
    expect(await r.json()).toEqual({ revoked: 2, current: false });
    for (const t of [pc, pc2]) expect((await call(t, "GET", "/v1/me")).status).toBe(401);
    for (const t of [mac, other]) expect((await call(t, "GET", "/v1/me")).status).toBe(200);
    expect(await (await call(mac, "DELETE", "/v1/sessions?device=pc-0002-bbbb")).json()).toEqual({ revoked: 0, current: false });
    expect((await call(mac, "DELETE", "/v1/sessions?device=mac-0001-aaaa")).status).toBe(400);
    expect((await call(mac, "DELETE", "/v1/sessions?device=%27%20OR%201")).status).toBe(400);
  });

  it("moves a device's last use on as it syncs, not once an hour", async () => {
    const cli = await signIn("last-seen@example.com");
    const lib = await newLibrary(cli);
    const user = "(SELECT id FROM users WHERE email = 'last-seen@example.com')";
    const seen = async () => (await E.DB.prepare(`SELECT last_seen FROM sessions WHERE user_id = ${user}`).first<any>()).last_seen as number;
    await E.DB.prepare(`UPDATE sessions SET last_seen = last_seen - 120000 WHERE user_id = ${user}`).run();
    expect(Date.now() - await seen()).toBeGreaterThan(110_000);
    expect((await call(cli, "GET", `/v1/libraries/${lib}/head`)).status).toBe(200);
    await eventually(seen, (t) => Date.now() - t < 30_000);
    const listed = ((await (await call(cli, "GET", "/v1/sessions")).json() as any).sessions as any[])[0].last_seen as number;
    expect(Date.now() - listed).toBeLessThan(30_000);
  });

  it("doesn't let another account end a session it knows the id of", async () => {
    const mine = await signIn("victim-dev@example.com"), theirs = await signIn("other-dev@example.com");
    const id = ((await (await call(mine, "GET", "/v1/sessions")).json() as any).sessions as any[])[0].id;
    expect((await call(theirs, "DELETE", `/v1/sessions/${id}`)).status).toBe(404);
    expect((await call(mine, "GET", "/v1/me")).status).toBe(200);
  });

  it("signs out everywhere, this device too, and signing out closes the feed", async () => {
    const email = "everywhere@example.com";
    const a = await signIn(email), b = await signIn(email), c = await signIn(email);
    const lib = await newLibrary(a);
    const fc = await live(c, lib);
    expect((await call(c, "POST", "/v1/auth/logout")).status).toBe(200);
    await eventually(async () => fc.st.closed, (x) => x === 4401);
    expect(await (await call(a, "DELETE", "/v1/sessions")).json()).toEqual({ revoked: 2, current: true });
    for (const t of [a, b]) expect((await call(t, "GET", "/v1/me")).status).toBe(401);
  });
});
