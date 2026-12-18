import { SignJWT, createLocalJWKSet, exportJWK, exportPKCS8, generateKeyPair } from "jose";
import { afterEach, beforeAll, describe, expect, it } from "vitest";
import api from "../api/src/index";
import { standIn, unseal } from "../api/src/apple";
import { sha256hex } from "../api/src/http";
import { E, call } from "./helpers";

const CLIENT = "com.ohmynotes.app";
let signer: CryptoKey, p8: string;
const sent: { url: string; body: URLSearchParams }[] = [];

beforeAll(async () => {
  const pair = await generateKeyPair("ES256", { extractable: true });
  signer = pair.privateKey as CryptoKey;
  const jwk = { ...(await exportJWK(pair.publicKey)), kid: "apple-test", alg: "ES256" };
  p8 = await exportPKCS8((await generateKeyPair("ES256", { extractable: true })).privateKey);
  standIn(createLocalJWKSet({ keys: [jwk] }), async (input, init) => {
    const url = String(input);
    sent.push({ url, body: new URLSearchParams(String(init?.body ?? "")) });
    if (url.endsWith("/auth/token")) return Response.json({ access_token: "a", refresh_token: `r-${sent.length}`, id_token: "x" });
    return new Response(null, { status: 200 });
  });
});
afterEach(() => { sent.length = 0; });

async function token(claims: Record<string, unknown>, nonce: string, over: { aud?: string; iss?: string } = {}) {
  return new SignJWT({ nonce: await sha256hex(nonce), ...claims }).setProtectedHeader({ alg: "ES256", kid: "apple-test" })
    .setIssuer(over.iss ?? "https://appleid.apple.com").setAudience(over.aud ?? CLIENT).setIssuedAt().setExpirationTime("5m").sign(signer);
}

const ctx = () => ({ waitUntil() {}, passThroughOnException() {}, props: {} }) as unknown as ExecutionContext;
const withKey = (over: Record<string, unknown> = {}) => ({ ...E, APPLE_P8: p8, APPLE_KEY_ID: "KEY123", APPLE_TEAM_ID: "TEAM123", ...over });
const apple = (env: any, b: Record<string, unknown>) => api.fetch(new Request("https://api.test/v1/auth/apple", { method: "POST", headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json" }, body: JSON.stringify({ platform: "ios", device_id: "iphone-1", device_name: "iPhone", ...b }) }), env, ctx());

describe("Sign in with Apple", () => {
  it("makes an account, trades the code for a refresh token and keeps it sealed", async () => {
    const env = withKey();
    const r = await apple(env, { identity_token: await token({ sub: "apple-1", email: "one@example.com", email_verified: "true" }, "n1"), nonce: "n1", authorization_code: "code-1", name: "One Person" });
    expect(r.status).toBe(200);
    const j = (await r.json()) as any;
    expect(j.token).toMatch(/^qs_/);
    expect(j.user).toMatchObject({ email: "one@example.com", name: "One Person" });
    expect((await call(j.token, "GET", "/v1/me")).status).toBe(200);
    const trade = sent.find((s) => s.url.endsWith("/auth/token"))!;
    expect(trade.body.get("code")).toBe("code-1");
    expect(trade.body.get("client_id")).toBe(CLIENT);
    expect(trade.body.get("client_secret")!.split(".")).toHaveLength(3);
    const row = await E.DB.prepare("SELECT refresh_sealed FROM apple_tokens WHERE subject = 'apple-1'").first();
    expect(row.refresh_sealed).not.toContain("r-");
    expect(await unseal(env, row.refresh_sealed)).toMatch(/^r-/);
    const id = await E.DB.prepare("SELECT provider FROM identities WHERE subject = 'apple-1'").first();
    expect(id.provider).toBe("apple");
  });

  it("turns away a wrong nonce, another app's token, another issuer, and a token not from Apple's keys", async () => {
    const env = withKey();
    const bad = [
      { identity_token: await token({ sub: "apple-2" }, "right"), nonce: "wrong" },
      { identity_token: await token({ sub: "apple-2" }, "n", { aud: "com.other.app" }), nonce: "n" },
      { identity_token: await token({ sub: "apple-2" }, "n", { iss: "https://evil.example" }), nonce: "n" },
      { identity_token: await new SignJWT({ sub: "apple-2", nonce: await sha256hex("n") }).setProtectedHeader({ alg: "ES256", kid: "apple-test" }).setIssuer("https://appleid.apple.com").setAudience(CLIENT).setExpirationTime("5m").sign((await generateKeyPair("ES256")).privateKey), nonce: "n" },
      { identity_token: await token({ sub: "apple-2" }, "n") },
    ];
    for (const b of bad) expect((await apple(env, b)).status, JSON.stringify(b).slice(0, 60)).toBeGreaterThanOrEqual(400);
    expect(await E.DB.prepare("SELECT 1 FROM identities WHERE subject = 'apple-2'").first()).toBeNull();
  });

  it("joins a verified email to the Google account that has it, but never a relay address", async () => {
    const env = withKey();
    const g = await call(null, "POST", "/v1/auth/google", { id_token: "dev:both@example.com", device_id: "mac", device_name: "Mac", platform: "macos" });
    const gUser = ((await g.json()) as any).user.id;
    const a = (await (await apple(env, { identity_token: await token({ sub: "apple-3", email: "Both@example.com", email_verified: true }, "n"), nonce: "n" })).json()) as any;
    expect(a.user.id).toBe(gUser);
    const unverified = (await (await apple(env, { identity_token: await token({ sub: "apple-4", email: "both@example.com", email_verified: false }, "n"), nonce: "n" })).json()) as any;
    expect(unverified.user.id).not.toBe(gUser);
    const relay = (await (await apple(env, { identity_token: await token({ sub: "apple-5", email: "abc@privaterelay.appleid.com", email_verified: true, is_private_email: true }, "n"), nonce: "n" })).json()) as any;
    expect(relay.user.id).not.toBe(gUser);
    expect(relay.user.email).toBe("abc@privaterelay.appleid.com");
  });

  it("signs in again to the same account (Apple sends the email only the first time)", async () => {
    const env = withKey();
    const first = (await (await apple(env, { identity_token: await token({ sub: "apple-6", email: "six@example.com", email_verified: true }, "n"), nonce: "n" })).json()) as any;
    const again = (await (await apple(env, { identity_token: await token({ sub: "apple-6" }, "m"), nonce: "m" })).json()) as any;
    expect(again.user.id).toBe(first.user.id);
    expect(again.user.email).toBe("six@example.com");
  });

  it("revokes at Apple when the account is deleted, and skips it without the .p8 key", async () => {
    const env = withKey();
    const j = (await (await apple(env, { identity_token: await token({ sub: "apple-7", email: "seven@example.com", email_verified: true }, "n"), nonce: "n", authorization_code: "c7" })).json()) as any;
    sent.length = 0;
    const del = await api.fetch(new Request("https://api.test/v1/me", { method: "DELETE", headers: { "Oh-My-Note-Protocol": "1", Authorization: `Bearer ${j.token}`, "Content-Type": "application/json" }, body: JSON.stringify({ confirm: "seven@example.com" }) }), env, ctx());
    expect(del.status).toBe(202);
    const revoke = sent.find((s) => s.url.endsWith("/auth/revoke"))!;
    expect(revoke.body.get("token")).toMatch(/^r-/);
    expect(revoke.body.get("token_type_hint")).toBe("refresh_token");
    expect(await E.DB.prepare("SELECT 1 FROM apple_tokens WHERE subject = 'apple-7'").first()).toBeNull();

    const bare = { ...E };
    sent.length = 0;
    const k = (await (await apple(bare, { identity_token: await token({ sub: "apple-8", email: "eight@example.com", email_verified: true }, "n"), nonce: "n", authorization_code: "c8" })).json()) as any;
    expect(k.token).toMatch(/^qs_/);
    expect(sent).toHaveLength(0);
    const del2 = await api.fetch(new Request("https://api.test/v1/me", { method: "DELETE", headers: { "Oh-My-Note-Protocol": "1", Authorization: `Bearer ${k.token}`, "Content-Type": "application/json" }, body: JSON.stringify({ confirm: "eight@example.com" }) }), bare, ctx());
    expect(del2.status).toBe(202);
  });

  it("reads the .p8 however it was stored: the file, hex from the keychain, or the bare body", async () => {
    const hex = Buffer.from(p8).toString("hex"), bare = p8.replace(/-----[A-Z ]+-----/g, "").replace(/\s+/g, "");
    for (const [i, key] of [hex, bare, p8.replace(/\n/g, "\\n")].entries()) {
      sent.length = 0;
      const r = await apple(withKey({ APPLE_P8: key }), { identity_token: await token({ sub: `apple-p8-${i}`, email: `p8-${i}@example.com`, email_verified: true }, "n"), nonce: "n", authorization_code: "c" });
      expect(r.status).toBe(200);
      expect(sent.find((s) => s.url.endsWith("/auth/token"))?.body.get("client_secret")?.split(".")).toHaveLength(3);
    }
  });

  it("keeps the closed beta: a new Apple account needs an allowlist entry", async () => {
    const env = withKey({ SIGNUP: undefined });
    const r = await apple(env, { identity_token: await token({ sub: "apple-9", email: "x@privaterelay.appleid.com", email_verified: true }, "n"), nonce: "n" });
    expect(r.status).toBe(403);
    expect(JSON.stringify(await r.json())).toContain("closed_beta");
  });
});

describe("Ways to sign in (POST/DELETE /v1/me/sign-ins)", () => {
  const req = (env: any, token: string, method: string, path: string, b?: unknown) => api.fetch(new Request(`https://api.test${path}`, { method, headers: { "Oh-My-Note-Protocol": "1", Authorization: `Bearer ${token}`, "Content-Type": "application/json" }, body: b === undefined ? undefined : JSON.stringify(b) }), env, ctx());
  const google = async (env: any, email: string) => ((await (await api.fetch(new Request("https://api.test/v1/auth/google", { method: "POST", headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json" }, body: JSON.stringify({ id_token: `dev:${email}`, device_id: `d-${email}`, device_name: "Mac", platform: "macos" }) }), env, ctx())).json()) as any).token as string;
  const viaApple = async (sub: string, email: string, code?: string) => ({ provider: "apple", identity_token: await token({ sub, email, email_verified: true }, "n"), nonce: "n", ...(code ? { authorization_code: code } : {}) });
  const ways = async (env: any, t: string) => ((await (await req(env, t, "GET", "/v1/me")).json()) as any).sign_ins.map((s: any) => s.provider);

  it("adds Apple to a Google account, signs in with either to the same account, and takes one away but never the last", async () => {
    const env = withKey();
    const t = await google(env, "link-1@example.com");
    expect(await ways(env, t)).toEqual(["google"]);
    const r = await req(env, t, "POST", "/v1/me/sign-ins", await viaApple("apple-link-1", "relay-1@privaterelay.appleid.com", "code-l1"));
    expect(r.status).toBe(200);
    expect(((await r.json()) as any).sign_ins).toEqual([{ provider: "google", email: "link-1@example.com" }, { provider: "apple", email: "relay-1@privaterelay.appleid.com" }]);
    expect(sent.some((s) => s.body.get("code") === "code-l1")).toBe(true);
    const a = (await (await apple(env, { identity_token: await token({ sub: "apple-link-1", email: "relay-1@privaterelay.appleid.com" }, "n"), nonce: "n" })).json()) as any;
    const me = async (tok: string) => ((await (await req(env, tok, "GET", "/v1/me")).json()) as any).user.id;
    expect(await me(a.token)).toBe(await me(t));
    expect((await req(env, t, "POST", "/v1/me/sign-ins", await viaApple("apple-link-1", "relay-1@privaterelay.appleid.com"))).status).toBe(200);
    expect(await ways(env, t)).toEqual(["google", "apple"]);
    expect((await req(env, t, "POST", "/v1/me/sign-ins", await viaApple("apple-link-other", "o@example.com"))).status).toBe(403);
    sent.length = 0;
    const d = await req(env, t, "DELETE", "/v1/me/sign-ins/apple");
    expect(d.status).toBe(200);
    expect(sent.some((s) => s.url.endsWith("/auth/revoke"))).toBe(true);
    expect(await ways(env, t)).toEqual(["google"]);
    expect((await req(env, t, "DELETE", "/v1/me/sign-ins/google")).status).toBe(403);
    expect(await ways(env, t)).toEqual(["google"]);
    expect((await req(env, t, "DELETE", "/v1/me/sign-ins/github")).status).toBe(400);
  });

  it("takes over an empty account the other way made, and refuses one that has folders", async () => {
    const env = withKey();
    const empty = (await (await apple(env, { identity_token: await token({ sub: "apple-link-2", email: "two@privaterelay.appleid.com", email_verified: true }, "n"), nonce: "n" })).json()) as any;
    const t = await google(env, "link-2@example.com");
    const r = await req(env, t, "POST", "/v1/me/sign-ins", await viaApple("apple-link-2", "two@privaterelay.appleid.com"));
    expect(r.status).toBe(200);
    expect(await ways(env, t)).toEqual(["google", "apple"]);
    expect((await req(env, empty.token, "GET", "/v1/me")).status).toBe(401);
    const audit = await E.DB.prepare("SELECT detail FROM audit WHERE kind = 'link' ORDER BY time DESC LIMIT 1").first();
    expect(audit.detail).toContain("empty account");

    const full = (await (await apple(env, { identity_token: await token({ sub: "apple-link-3", email: "three@privaterelay.appleid.com", email_verified: true }, "n"), nonce: "n" })).json()) as any;
    expect((await req(env, full.token, "POST", "/v1/libraries", { name: "Notes", format: 1 })).status).toBeLessThan(300);
    const g = await google(env, "link-3@example.com");
    const refused = await req(env, g, "POST", "/v1/me/sign-ins", await viaApple("apple-link-3", "three@privaterelay.appleid.com"));
    expect(refused.status).toBe(403);
    expect(await ways(env, g)).toEqual(["google"]);
    expect((await req(env, full.token, "GET", "/v1/me")).status).toBe(200);
  });

  it("keeps this account's own sign-in when the empty one had both", async () => {
    const env = withKey();
    const empty = (await (await apple(env, { identity_token: await token({ sub: "apple-link-4", email: "four@privaterelay.appleid.com", email_verified: true }, "n"), nonce: "n" })).json()) as any;
    expect((await req(env, empty.token, "POST", "/v1/me/sign-ins", { provider: "google", id_token: "dev:spare-4@example.com" })).status).toBe(200);
    const t = await google(env, "link-4@example.com");
    expect((await req(env, t, "POST", "/v1/me/sign-ins", await viaApple("apple-link-4", "four@privaterelay.appleid.com"))).status).toBe(200);
    const all = ((await (await req(env, t, "GET", "/v1/me")).json()) as any).sign_ins;
    expect(all).toEqual([{ provider: "google", email: "link-4@example.com" }, { provider: "apple", email: "four@privaterelay.appleid.com" }]);
  });
});
