import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { INLINE_BLOB } from "../api/src/account";
import { P, encodeBatch, type Head } from "../shared/api";
import { encodeCommit, encodeTree, objectSha } from "../shared/objects";
import { BASE, E, accountStub, call, commit, enc, inDO, newLibrary, put, signIn } from "./helpers";

describe("api", () => {
  it("answers status without signing in, and wants the protocol header", async () => {
    expect((await SELF.fetch(`${BASE}/v1/status`)).status).toBe(200);
    const r = await SELF.fetch(`${BASE}/v1/me`);
    expect(r.status).toBe(426);
    expect(await r.json()).toMatchObject({ error: { code: "upgrade_required" } });
    expect((await call("qs_nope", "GET", "/v1/me")).status).toBe(401);
  });

  it("signs in once per Google account", async () => {
    const a = await signIn("a@example.com"), b = await signIn("a@example.com");
    expect(a).not.toBe(b);
    const me1 = await (await call(a, "GET", "/v1/me")).json() as any, me2 = await (await call(b, "GET", "/v1/me")).json() as any;
    expect(me1.user.id).toBe(me2.user.id);
    expect(me1.usage.quota).toBe(P.quota_bytes);
    await call(a, "POST", "/v1/auth/logout");
    expect((await call(a, "GET", "/v1/me")).status).toBe(401);
  });

  it("moves a head by compare-and-swap, once its objects are stored", async () => {
    const t = await signIn("head@example.com");
    const lib = await newLibrary(t);
    expect(await (await call(t, "GET", `/v1/libraries/${lib}/head`)).json()).toEqual({ commit: null, seq: 0 });
    const c1 = await commit(t, { "a.md": "a" }, null);
    let r = await call(t, "POST", `/v1/libraries/${lib}/head`, { expect: null, commit: c1 });
    expect(await r.json()).toEqual({ commit: c1, seq: 1 });
    const c2 = await commit(t, { "a.md": "a2" }, null);
    r = await call(t, "POST", `/v1/libraries/${lib}/head`, { expect: null, commit: c2 });
    expect(r.status).toBe(409);
    expect(await r.json()).toMatchObject({ error: { code: "head_moved" } });
    const unuploaded = enc.encode("never uploaded");
    const blob = await objectSha("blob", unuploaded);
    const c3Tree = await put(t, "tree", encodeTree([{ name: "a.md", kind: "file", sha: blob, size: unuploaded.length }]));
    const c3 = await put(t, "commit", encodeCommit({ v: 1, tree: c3Tree, parent: c1, device: "d", device_name: "Mac", time: 1, message: "m", enc: "none", format: 6, app: "test" }));
    r = await call(t, "POST", `/v1/libraries/${lib}/head`, { expect: c1, commit: c3 });
    expect(r.status).toBe(409);
    expect(await r.json()).toMatchObject({ error: { code: "missing_objects", missing: [blob] } });
    expect(await (await call(t, "POST", "/v1/objects/missing", { shas: [blob, c1] })).json()).toEqual({ missing: [blob] });
    await put(t, "blob", unuploaded);
    r = await call(t, "POST", `/v1/libraries/${lib}/head`, { expect: c1, commit: c3 });
    expect(((await r.json()) as Head).seq).toBe(2);
    const log = await (await call(t, "GET", `/v1/libraries/${lib}/log`)).json() as any;
    expect(log.commits.map((c: any) => c.commit)).toEqual([c3, c1]);
  });

  it("checks objects against their ids and keeps accounts apart", async () => {
    const a = await signIn("one@example.com"), b = await signIn("two@example.com");
    const sha = await objectSha("blob", enc.encode("x"));
    expect((await call(a, "PUT", `/v1/objects/${sha}`, enc.encode("not x"), { [P.headers.object]: "blob" })).status).toBe(400);
    const s = await put(a, "blob", enc.encode("secret"));
    expect((await call(a, "GET", `/v1/objects/${s}`)).status).toBe(200);
    expect((await call(b, "GET", `/v1/objects/${s}`)).status).toBe(404);
    const lib = await newLibrary(a);
    expect((await call(b, "GET", `/v1/libraries/${lib}/head`)).status).toBe(404);
    const r = await call(a, "POST", "/v1/objects/batch", { shas: [s, sha] });
    expect(new TextDecoder().decode(await r.arrayBuffer())).toBe(`${s} blob 6\nsecret`);
  });

  it("takes many objects in one upload, all or none", async () => {
    const t = await signIn("upload@example.com");
    const a = enc.encode("aaa"), b = enc.encode("bb");
    const tr = encodeTree([{ name: "a.md", kind: "file", sha: await objectSha("blob", a), size: 3 }]);
    const body = encodeBatch([[await objectSha("blob", a), "blob", a], [await objectSha("blob", b), "blob", b], [await objectSha("tree", tr), "tree", tr]]);
    expect((await call(t, "POST", "/v1/objects/upload", body)).status).toBe(200);
    expect(await (await call(t, "POST", "/v1/objects/missing", { shas: [await objectSha("blob", a), await objectSha("tree", tr)] })).json()).toEqual({ missing: [] });
    const bad = encodeBatch([[await objectSha("blob", a), "blob", b]]);
    expect((await call(t, "POST", "/v1/objects/upload", bad)).status).toBe(400);
    const whole = new Uint8Array(P.max_request_bytes).fill(7);
    expect((await call(t, "POST", "/v1/objects/upload", encodeBatch([[await objectSha("blob", whole), "blob", whole]]))).status).toBe(200);
  });

  it("keeps small blobs in the account and bigger ones in R2, read back the same way", async () => {
    const t = await signIn("inline@example.com");
    const user = ((await (await call(t, "GET", "/v1/me")).json()) as any).user.id;
    const small = enc.encode("a note"), big = new Uint8Array(INLINE_BLOB + 1).fill(120), edge = new Uint8Array(INLINE_BLOB).fill(121);
    const [s, b, e] = [await put(t, "blob", small), await put(t, "blob", big), await objectSha("blob", edge)];
    expect((await call(t, "POST", "/v1/objects/upload", encodeBatch([[e, "blob", edge]]))).status).toBe(200);
    const inR2 = async (sha: string) => (await E.OBJECTS.list({ prefix: `u/${user}/o/${sha}` })).objects.length;
    expect([await inR2(s), await inR2(e), await inR2(b)]).toEqual([0, 0, 1]);
    for (const [sha, bytes] of [[s, small], [e, edge], [b, big]] as const) {
      for (const hint of [{}, { [P.headers.object]: "blob" }]) {
        const r = await call(t, "GET", `/v1/objects/${sha}`, undefined, hint);
        expect([r.status, r.headers.get(P.headers.object), new Uint8Array(await r.arrayBuffer()).length]).toEqual([200, "blob", bytes.length]);
      }
    }
    const r = await call(t, "POST", "/v1/objects/batch", { shas: [s, b] });
    expect(new TextDecoder().decode((await r.arrayBuffer()).slice(0, 60))).toContain(`${s} blob 6\na note`);
  });

  it("refuses uploads past the account's space", async () => {
    const t = await signIn("full@example.com");
    const me = await (await call(t, "GET", "/v1/me")).json() as any;
    await inDO(accountStub(me.user.id), (o) => o.setQuota(10));
    const r = await call(t, "PUT", `/v1/objects/${await objectSha("blob", enc.encode("x".repeat(11)))}`, enc.encode("x".repeat(11)), { [P.headers.object]: "blob" });
    expect(r.status).toBe(413);
    expect(await r.json()).toMatchObject({ error: { code: "quota_exceeded" } });
  });
});
