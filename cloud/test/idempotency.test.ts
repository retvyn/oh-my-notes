import { describe, expect, it } from "vitest";
import api from "../api/src/index";
import { INLINE_BLOB } from "../api/src/account";
import { PIECE, doBucket } from "../api/src/blobs";
import { P, decodeFramed, encodeBatch, encodeFramed, type Changes, type Export, type Head, type Library } from "../shared/api";
import { compareNames, encodeCommit, encodeTree, objectSha, type Kind } from "../shared/objects";
import vectors from "../shared/e2ee-library.json";
import { DAY, E, accountStub, call, commit, drain, enc, eventually, inDO, move, newLibrary, noJob, put, signIn, userOf } from "./helpers";

const V3 = { [P.headers.protocol]: String(P.protocol) };
const call3 = (t: string, method: string, path: string, body?: unknown, extra: Record<string, string> = {}) =>
  call(t, method, path, body, { ...V3, ...extra });

type Obj = [string, Kind, Uint8Array];
const objs = (c: (typeof vectors.commits)[number]): Obj[] =>
  c.objects.map(([s, k, b]) => [s, k as Kind, Uint8Array.from(atob(b), (x) => x.charCodeAt(0))]);

const cx = () => ({ waitUntil() {}, passThroughOnException() {}, props: {} }) as unknown as ExecutionContext;

describe("idempotency & concurrency", () => {
  it("POST /v1/libraries: client id & Idempotency-Key are idempotent sequentially and concurrently, and isolate tenants", async () => {
    const a = await signIn("idem-lib-a@example.com");
    const b = await signIn("idem-lib-b@example.com");
    const cid = "l_aaaaaaaaaaaaaaaaaaaaaaaaaa";

    const r1 = await call3(a, "POST", "/v1/libraries", { id: cid, name: "Notes", format: 6 });
    expect(r1.status).toBe(201);
    const l1 = (await r1.json()) as Library;
    expect(l1.id).toBe(cid);

    const r2 = await call3(a, "POST", "/v1/libraries", { id: cid, name: "Notes", format: 6 });
    expect(r2.status).toBe(200);
    expect((await r2.json()) as Library).toEqual(l1);

    // Another user cannot hijack or inject keys into a's library id
    const hijack = await call3(b, "POST", "/v1/libraries", {
      id: cid, name: "Stolen", format: 6, enc: "x1", meta: "bWV0YQ==", keys: [{ epoch: 9, box: "ZXZpbA==" }],
    });
    expect(hijack.status).toBe(403);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(cid).first()).n).toBe(0);

    // Invalid client id rejected
    expect((await call3(a, "POST", "/v1/libraries", { id: "l_bad", name: "Bad", format: 6 })).status).toBe(400);

    // Concurrent double delivery with Idempotency-Key + sealed keys
    const keyHdr = { "Idempotency-Key": "create-vault-001" };
    const body = { name: "", format: 6, enc: "x1", meta: "c2VhbGVk", keys: [{ epoch: 1, box: "azE=" }] };
    const [c1, c2] = await Promise.all([
      call3(a, "POST", "/v1/libraries", body, keyHdr),
      call3(a, "POST", "/v1/libraries", body, keyHdr),
    ]);
    expect([c1.status, c2.status].sort()).toEqual([200, 201]);
    const [j1, j2] = [(await c1.json()) as Library, (await c2.json()) as Library];
    expect(j1.id).toBe(j2.id);
    expect(j1.id).toMatch(/^l_[a-z2-7]{26}$/);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(j1.id).first()).n).toBe(1);

    // Different user using the same Idempotency-Key gets their own distinct library
    const bLib = await call3(b, "POST", "/v1/libraries", body, keyHdr);
    expect(bLib.status).toBe(201);
    expect(((await bLib.json()) as Library).id).not.toBe(j1.id);
  });

  it("POST /v1/libraries/:id/encrypt: never poisons keys on failure, and retries sequentially & concurrently idempotently", async () => {
    const t = await signIn("idem-enc@example.com");
    const lib = await newLibrary(t, "Plain");
    const p1 = await commit(t, { "a.md": "hello" }, null);
    await move(t, lib, null, p1);
    const [c1, c2] = vectors.commits;
    const encBody = { expect: p1, commits: [c1.commit, c2.commit], meta: "bWV0YQ==", keys: [{ epoch: 1, box: "Kw==" }] };

    // Failed attempt (missing sealed objects -> 409) must NOT insert library_keys
    const fail1 = await call3(t, "POST", `/v1/libraries/${lib}/encrypt`, encBody);
    expect(fail1.status).toBe(409);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(lib).first()).n).toBe(0);

    // Upload objects and fail with wrong expect -> still 0 library_keys
    for (const c of [c1, c2]) expect((await call3(t, "POST", "/v1/objects/upload", encodeBatch(objs(c)))).status).toBe(200);
    const fail2 = await call3(t, "POST", `/v1/libraries/${lib}/encrypt`, { ...encBody, expect: null });
    expect(fail2.status).toBe(409);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(lib).first()).n).toBe(0);

    // Pre-existing stale key during migration is replaced on initial none -> x1 transition
    await E.DB.prepare("INSERT INTO library_keys (library_id, epoch, box, created_at) VALUES (?, 1, 'c3RhbGU=', ?)").bind(lib, Date.now()).run();

    // Concurrent double delivery of valid encrypt
    const [e1, e2] = await Promise.all([
      call3(t, "POST", `/v1/libraries/${lib}/encrypt`, encBody),
      call3(t, "POST", `/v1/libraries/${lib}/encrypt`, encBody),
    ]);
    expect(e1.status).toBe(200);
    expect(e2.status).toBe(200);
    const h1 = (await e1.json()) as Head;
    expect(h1).toEqual(await e2.json());
    expect(h1.commit).toBe(c2.commit);
    const ks = (await (await call3(t, "GET", `/v1/libraries/${lib}/keys`)).json()) as any;
    expect(ks).toEqual({ keys: [{ epoch: 1, box: "Kw==" }] });

    // Sequential retry with exact same body returns 200 idempotently
    const retry = await call3(t, "POST", `/v1/libraries/${lib}/encrypt`, encBody);
    expect(retry.status).toBe(200);
    expect(await retry.json()).toEqual(h1);

    // Empty library encrypt retry is also idempotent
    const empty = await newLibrary(t, "Empty");
    const emptyBody = { expect: null, commits: [], meta: "bWV0YQ==", keys: [{ epoch: 1, box: "Kw==" }] };
    const rEmpty1 = await call3(t, "POST", `/v1/libraries/${empty}/encrypt`, emptyBody);
    const rEmpty2 = await call3(t, "POST", `/v1/libraries/${empty}/encrypt`, emptyBody);
    expect([rEmpty1.status, rEmpty2.status]).toEqual([200, 200]);
    expect(await rEmpty1.json()).toEqual({ commit: null, seq: 0 });
    expect(await rEmpty2.json()).toEqual({ commit: null, seq: 0 });
  });

  it("PUT /v1/objects/:sha & store(): skips R2 put & rate limit on retry, refcounts in-flight reservations, releases on failure", async () => {
    const t = await signIn("idem-obj@example.com");
    const user = await userOf(t);
    const big = new Uint8Array(INLINE_BLOB + 1024).fill(42);
    const sha = await objectSha("blob", big);

    // Concurrent double PUT
    const [p1, p2] = await Promise.all([
      call(t, "PUT", `/v1/objects/${sha}`, big, { [P.headers.object]: "blob" }),
      call(t, "PUT", `/v1/objects/${sha}`, big, { [P.headers.object]: "blob" }),
    ]);
    expect([p1.status, p2.status]).toEqual([200, 200]);

    // Retry when already stored: skips OBJECTS.put AND skips upload rate limit deduction
    let r2Puts = 0;
    const spyEnv = {
      ...E,
      OBJECTS: new Proxy(E.OBJECTS, {
        get(target, prop) {
          if (prop === "put") return (...args: unknown[]) => { r2Puts++; return target.put(...args); };
          const v = Reflect.get(target, prop);
          return typeof v === "function" ? v.bind(target) : v;
        },
      }),
    };
    const tokensBefore = await inDO(accountStub(user), (o) => o.buckets.get("upload")?.tokens ?? P.upload_bytes_per_hour);
    const retryRes = await api.fetch(new Request(`https://api.test/v1/objects/${sha}`, {
      method: "PUT",
      headers: { Authorization: `Bearer ${t}`, [P.headers.protocol]: "1", [P.headers.object]: "blob" },
      body: big,
    }), spyEnv, cx());
    expect(retryRes.status).toBe(200);
    expect(r2Puts).toBe(0);
    const tokensAfter = await inDO(accountStub(user), (o) => o.buckets.get("upload")?.tokens ?? P.upload_bytes_per_hour);
    expect(tokensAfter).toBeGreaterThanOrEqual(tokensBefore);

    // Direct in-flight reservation refcount check on Account DO
    const inflightSha = "1".repeat(40);
    const refRes = await inDO(accountStub(user), (o) => {
      const a = o.reserve(inflightSha, 100_000);
      const b = o.reserve(inflightSha, 100_000);
      o.release(inflightSha);
      const stillThere = o.sql.exec("SELECT state FROM objects WHERE sha = ?", inflightSha).toArray().length;
      o.stored(inflightSha);
      const afterStored = o.reserve(inflightSha, 100_000);
      return { a, b, stillThere, afterStored };
    });
    expect(refRes).toEqual({ a: "reserved", b: "reserved", stillThere: 1, afterStored: "have" });

    // store() releases failed reservations when OBJECTS.put throws
    const failBlob = new Uint8Array(INLINE_BLOB + 2048).fill(99);
    const failSha = await objectSha("blob", failBlob);
    const usedBefore = await inDO(accountStub(user), (o) => o.used());
    const brokenEnv = {
      ...E,
      OBJECTS: { ...E.OBJECTS, put: async () => { throw new Error("r2 down"); } },
    };
    const failUp = await api.fetch(new Request("https://api.test/v1/objects/upload", {
      method: "POST",
      headers: { Authorization: `Bearer ${t}`, [P.headers.protocol]: "1" },
      body: encodeBatch([[failSha, "blob", failBlob]]),
    }), brokenEnv, cx());
    expect(failUp.status).toBe(500);
    const usedAfter = await inDO(accountStub(user), (o) => o.used());
    expect(usedAfter).toBe(usedBefore);
    expect(await inDO(accountStub(user), (o) => o.sql.exec("SELECT 1 FROM objects WHERE sha = ?", failSha).toArray().length)).toBe(0);
  });

  it("POST /head & /commit: sequential and concurrent retries return 200 with same head", async () => {
    const t = await signIn("idem-move@example.com");
    const lib = await newLibrary(t);
    const c1 = await commit(t, { "a.md": "v1" }, null);

    // Concurrent double /head
    const [r1, r2] = await Promise.all([
      call(t, "POST", `/v1/libraries/${lib}/head`, { expect: null, commit: c1 }),
      call(t, "POST", `/v1/libraries/${lib}/head`, { expect: null, commit: c1 }),
    ]);
    expect([r1.status, r2.status]).toEqual([200, 200]);
    const h1 = (await r1.json()) as Head;
    expect(h1).toEqual({ commit: c1, seq: 1 });
    expect(await r2.json()).toEqual(h1);

    // Sequential retry on /head
    const r3 = await call(t, "POST", `/v1/libraries/${lib}/head`, { expect: null, commit: c1 });
    expect(r3.status).toBe(200);
    expect(await r3.json()).toEqual(h1);

    // Concurrent + sequential double /commit
    const b2 = enc.encode("v2"), b2s = await objectSha("blob", b2);
    const tr2 = encodeTree([{ name: "a.md", kind: "file", sha: b2s, size: b2.length }]), tr2s = await objectSha("tree", tr2);
    const cm2 = encodeCommit({ v: 1, tree: tr2s, parent: c1, device: "d", device_name: "Mac", time: 2, message: "m", enc: "none", format: 6, app: "test" });
    const c2 = await objectSha("commit", cm2);
    const payload = encodeFramed({ expect: c1, commit: c2 }, [[b2s, "blob", b2], [tr2s, "tree", tr2], [c2, "commit", cm2]]);
    const [p1, p2] = await Promise.all([
      call(t, "POST", `/v1/libraries/${lib}/commit`, payload),
      call(t, "POST", `/v1/libraries/${lib}/commit`, payload),
    ]);
    expect([p1.status, p2.status]).toEqual([200, 200]);
    expect(await p1.json()).toEqual({ commit: c2, seq: 2 });
    expect(await p2.json()).toEqual({ commit: c2, seq: 2 });

    const p3 = await call(t, "POST", `/v1/libraries/${lib}/commit`, payload);
    expect(p3.status).toBe(200);
    expect(await p3.json()).toEqual({ commit: c2, seq: 2 });

    // Only 2 commits in log, and mismatched expect still returns 409
    const log = (await (await call(t, "GET", `/v1/libraries/${lib}/log`)).json()) as any;
    expect(log.commits.map((x: any) => x.commit)).toEqual([c2, c1]);
    expect((await call(t, "POST", `/v1/libraries/${lib}/head`, { expect: null, commit: c2 })).status).toBe(409);
  });

  it("DELETE /v1/libraries/:id & POST /undelete: idempotent sequentially and concurrently", async () => {
    const a = await signIn("idem-del-a@example.com");
    const b = await signIn("idem-del-b@example.com");
    const lib = await newLibrary(a, "Deletable");

    // Undelete on already-active library returns 200 idempotently
    const u0 = await call(a, "POST", `/v1/libraries/${lib}/undelete`);
    expect(u0.status).toBe(200);
    expect(((await u0.json()) as Library).id).toBe(lib);

    // Concurrent + sequential DELETE
    const [d1, d2] = await Promise.all([
      call(a, "DELETE", `/v1/libraries/${lib}`),
      call(a, "DELETE", `/v1/libraries/${lib}`),
    ]);
    expect([d1.status, d2.status]).toEqual([200, 200]);
    const deletedAt = (await E.DB.prepare("SELECT deleted_at FROM libraries WHERE id = ?").bind(lib).first()).deleted_at;
    expect(deletedAt).toBeGreaterThan(0);

    const d3 = await call(a, "DELETE", `/v1/libraries/${lib}`);
    expect(d3.status).toBe(200);
    expect((await E.DB.prepare("SELECT deleted_at FROM libraries WHERE id = ?").bind(lib).first()).deleted_at).toBe(deletedAt);
    expect((await call(b, "DELETE", `/v1/libraries/${lib}`)).status).toBe(404);

    // Concurrent + sequential undelete
    const [u1, u2] = await Promise.all([
      call(a, "POST", `/v1/libraries/${lib}/undelete`),
      call(a, "POST", `/v1/libraries/${lib}/undelete`),
    ]);
    expect([u1.status, u2.status]).toEqual([200, 200]);
    expect(((await u1.json()) as Library).id).toBe(lib);
    expect(((await u2.json()) as Library).id).toBe(lib);
    expect((await call(b, "POST", `/v1/libraries/${lib}/undelete`)).status).toBe(404);
  });

  it("POST /v1/keys/log & PUT /v1/keys/pair/:id: idempotent sequentially and concurrently", async () => {
    const t = await signIn("idem-keys@example.com");
    const t2 = await signIn("idem-keys@example.com");

    // Concurrent + sequential POST /v1/keys/log
    const [k1, k2] = await Promise.all([
      call3(t, "POST", "/v1/keys/log", { seq: 1, body: "genesis-rec" }),
      call3(t, "POST", "/v1/keys/log", { seq: 1, body: "genesis-rec" }),
    ]);
    expect([k1.status, k2.status]).toEqual([200, 200]);
    expect(await k1.json()).toEqual({ records: [{ seq: 1, body: "genesis-rec" }] });
    expect(await k2.json()).toEqual({ records: [{ seq: 1, body: "genesis-rec" }] });

    const k3 = await call3(t, "POST", "/v1/keys/log", { seq: 1, body: "genesis-rec" });
    expect(k3.status).toBe(200);
    expect((await call3(t, "POST", "/v1/keys/log", { seq: 1, body: "different" })).status).toBe(409);

    // Concurrent + sequential PUT /v1/keys/pair/:id
    const box = (await (await call3(t, "POST", "/v1/keys/pair")).json()) as { id: string };
    const [m1, m2] = await Promise.all([
      call3(t2, "PUT", `/v1/keys/pair/${box.id}`, { body: "n:hello:1" }),
      call3(t2, "PUT", `/v1/keys/pair/${box.id}`, { body: "n:hello:1" }),
    ]);
    expect([m1.status, m2.status]).toEqual([200, 200]);
    expect(await m1.json()).toEqual({ messages: [{ n: 1, body: "n:hello:1" }] });
    expect(await m2.json()).toEqual({ messages: [{ n: 1, body: "n:hello:1" }] });

    const m3 = await call3(t2, "PUT", `/v1/keys/pair/${box.id}`, { body: "n:hello:1" });
    expect(m3.status).toBe(200);
    expect(await m3.json()).toEqual({ messages: [{ n: 1, body: "n:hello:1" }] });
    expect(await (await call3(t, "GET", `/v1/keys/pair/${box.id}`)).json()).toEqual({ messages: [{ n: 1, body: "n:hello:1" }] });
  });

  it("POST /v1/me/export: concurrent requests coalesce on one running export without burning daily quota", async () => {
    const t = await signIn("idem-export@example.com");
    const user = await userOf(t);
    const lib = await newLibrary(t, "Docs");
    await move(t, lib, null, await commit(t, { "a.md": "hello" }, null));

    // Seed 5 failed exports today — they must NOT burn EXPORTS_PER_DAY
    const now = Date.now();
    for (let i = 0; i < 5; i++) {
      await E.DB.prepare("INSERT INTO exports (id, user_id, status, history, r2_key, created_at) VALUES (?, ?, 'failed', 0, ?, ?)")
        .bind(`x_fail_${i}`, user, `exports/${user}/x_fail_${i}.zip`, now).run();
    }

    const res = await Promise.all([
      call(t, "POST", "/v1/me/export", {}),
      call(t, "POST", "/v1/me/export", {}),
      call(t, "POST", "/v1/me/export", {}),
    ]);
    expect(res.map((r) => r.status)).toEqual([202, 202, 202]);
    const exports = (await Promise.all(res.map((r) => r.json()))) as Export[];
    expect(new Set(exports.map((e) => e.id)).size).toBe(1);
    const runningRows = await E.DB.prepare("SELECT COUNT(*) AS n FROM exports WHERE user_id = ? AND status = 'running'").bind(user).first();
    expect(runningRows.n).toBe(1);
    const failedRows = await E.DB.prepare("SELECT COUNT(*) AS n FROM exports WHERE user_id = ? AND status = 'failed'").bind(user).first();
    expect(failedRows.n).toBe(5);
    await drain(user, noJob("export"));
  });

  it("POST /v1/auth/email/start: concurrent requests send only one email and preserve its code", async () => {
    const sent: { to: string; subject: string }[] = [];
    const env = { ...E, EMAIL: { async send(m: { to: string; subject: string }) { sent.push(m); return { messageId: "m" }; } } };
    const req = (ip: string) => api.fetch(new Request("https://api.test/v1/auth/email/start", {
      method: "POST",
      headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json", "CF-Connecting-IP": ip },
      body: JSON.stringify({ email: "race-start@example.com" }),
    }), env, cx());

    const rs = await Promise.all([req("100.64.9.1"), req("100.64.9.2"), req("100.64.9.3")]);
    expect(rs.map((r) => r.status).sort()).toEqual([200, 429, 429]);
    expect(sent).toHaveLength(1);

    const code = sent[0].subject.match(/^(\d{6}) /)![1];
    const verify = await api.fetch(new Request("https://api.test/v1/auth/email/verify", {
      method: "POST",
      headers: { "Oh-My-Note-Protocol": "1", "Content-Type": "application/json", "CF-Connecting-IP": "100.64.9.4" },
      body: JSON.stringify({ email: "race-start@example.com", code, device_id: "d1", device_name: "Mac", platform: "macos" }),
    }), env, cx());
    expect(verify.status).toBe(200);
  });

  it("jobs dropLibrary & purge remove library_keys, key_boxes, and key_log", async () => {
    const t = await signIn("idem-purge@example.com");
    const user = await userOf(t);
    await call3(t, "POST", "/v1/keys/log", { seq: 1, body: "rec1" });
    await call3(t, "PUT", "/v1/keys/boxes", { boxes: [{ epoch: 1, recipient: "a".repeat(32), box: "B1" }] });
    const r = await call3(t, "POST", "/v1/libraries", { name: "", format: 6, enc: "x1", meta: "bWV0YQ==", keys: [{ epoch: 1, box: "K1" }] });
    const lib1 = ((await r.json()) as Library).id;
    const r2 = await call3(t, "POST", "/v1/libraries", { name: "", format: 6, enc: "x1", meta: "bWV0YQ==", keys: [{ epoch: 1, box: "K2" }] });
    const lib2 = ((await r2.json()) as Library).id;

    // Purge single library via dropLibrary
    await call3(t, "DELETE", `/v1/libraries/${lib1}`);
    await E.DB.prepare("UPDATE libraries SET deleted_at = ? WHERE id = ?").bind(Date.now() - 31 * DAY, lib1).run();
    await accountStub(user).dropLibraries(user, [lib1], true);
    await drain(user, noJob("drop"));
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(lib1).first()).n).toBe(0);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(lib2).first()).n).toBe(1);

    // Purge entire account removes remaining library_keys, key_boxes, key_log
    expect((await call3(t, "DELETE", "/v1/me", { confirm: "idem-purge@example.com" })).status).toBe(202);
    await drain(user, (jobs) => jobs.length === 0);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM library_keys WHERE library_id = ?").bind(lib2).first()).n).toBe(0);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM key_boxes WHERE user_id = ?").bind(user).first()).n).toBe(0);
    expect((await E.DB.prepare("SELECT COUNT(*) AS n FROM key_log WHERE user_id = ?").bind(user).first()).n).toBe(0);
  });

  it("speedups: compareNames UTF-8 equivalence, parallel R2 pull, sealed net byte accounting, and Blobs zero-copy complete", async () => {
    // 1. compareNames matches UTF-8 byte order on ASCII, CJK, BMP high, and supplementary plane
    const utf8Cmp = (a: string, b: string) => {
      const x = enc.encode(a), y = enc.encode(b);
      for (let i = 0; i < Math.min(x.length, y.length); i++) if (x[i] !== y[i]) return x[i] - y[i];
      return x.length - y.length;
    };
    const samples = ["", "a", "ab", "b", "A", "0", "\u007f", "\u0080", "é", "中文", "周报.xml", "｡", "\uffff", "\u{10000}", "\u{1f600}", "\u{1f601}", "\u{10ffff}"];
    for (const x of samples) {
      for (const y of samples) expect(Math.sign(compareNames(x, y)), `${x} vs ${y}`).toBe(Math.sign(utf8Cmp(x, y)));
    }

    // 2. Parallel R2 pull returns >64 KB blobs sorted smallest-first within budget
    const t = await signIn("idem-pull@example.com");
    const lib = await newLibrary(t);
    const b1 = new Uint8Array(INLINE_BLOB + 100).fill(1);
    const b2 = new Uint8Array(INLINE_BLOB + 200).fill(2);
    const b3 = new Uint8Array(INLINE_BLOB + 300).fill(3);
    const [s1, s2, s3] = [await put(t, "blob", b1), await put(t, "blob", b2), await put(t, "blob", b3)];
    const tr = await put(t, "tree", encodeTree([
      { name: "c.bin", kind: "file", sha: s3, size: b3.length },
      { name: "a.bin", kind: "file", sha: s1, size: b1.length },
      { name: "b.bin", kind: "file", sha: s2, size: b2.length },
    ]));
    const cm = await put(t, "commit", encodeCommit({ v: 1, tree: tr, parent: null, device: "d", device_name: "Mac", time: 1, message: "m", enc: "none", format: 6, app: "test" }));
    await move(t, lib, null, cm);
    const pr = await call(t, "POST", `/v1/libraries/${lib}/changes`, { from: null, budget: b1.length + b2.length });
    expect(pr.status).toBe(200);
    const [, got] = decodeFramed<Changes>(new Uint8Array(await pr.arrayBuffer()));
    const blobs = got.filter(([, k]) => k === "blob").map(([s, , bytes]) => [s, bytes.length]);
    expect(blobs).toEqual([[s1, b1.length], [s2, b2.length]]);

    // 3. Sealed verifySealed net byte accounting doesn't double-count replaced objects
    const eLib = ((await (await call3(t, "POST", "/v1/libraries", { name: "", format: 6, enc: "x1", meta: "bWV0YQ==", keys: [{ epoch: 1, box: "Kw==" }] })).json()) as Library).id;
    const [c1, c2] = vectors.commits;
    expect((await call3(t, "POST", `/v1/libraries/${eLib}/commit`, encodeFramed({ expect: null, commit: c1.commit }, objs(c1)))).status).toBe(200);
    const row1 = await eventually(() => E.DB.prepare("SELECT bytes, seq FROM libraries WHERE id = ?").bind(eLib).first(), (r: any) => r?.seq === 1);
    const c1Total = objs(c1).reduce((n, [, , b]) => n + b.length, 0);
    expect(row1.bytes).toBe(c1Total);
    expect((await call3(t, "POST", `/v1/libraries/${eLib}/commit`, encodeFramed({ expect: c1.commit, commit: c2.commit }, objs(c2)))).status).toBe(200);
    const row2 = await eventually(() => E.DB.prepare("SELECT bytes, seq FROM libraries WHERE id = ?").bind(eLib).first(), (r: any) => r?.seq === 2);
    const c2Added = objs(c2).reduce((n, [, , b]) => n + b.length, 0);
    expect(row2.bytes).toBeLessThan(c1Total + c2Added);

    // 4. Blobs zero-copy aligned complete + unaligned fallback + >8 MB staged put
    if (E.BLOBS) {
      const bucket = doBucket(E.BLOBS);
      const up = await bucket.createMultipartUpload("z/aligned");
      const part1 = new Uint8Array(2 * PIECE).map((_, i) => i & 255);
      const part2 = new Uint8Array(1234).map((_, i) => (i * 3) & 255);
      const r1 = await up.uploadPart(1, part1);
      const r2 = await up.uploadPart(2, part2);
      await up.complete([r1, r2]);
      const gotAligned = new Uint8Array(await (await bucket.get("z/aligned"))!.arrayBuffer());
      expect(gotAligned.length).toBe(part1.length + part2.length);
      expect(gotAligned.subarray(0, part1.length)).toEqual(part1);
      expect(gotAligned.subarray(part1.length)).toEqual(part2);

      // >8 MB concurrent PUTs stage safely without destroying stored blob
      const bigPut = new Uint8Array(9 * PIECE + 7).map((_, i) => (i * 11) & 255);
      await Promise.all([bucket.put("z/big", bigPut), bucket.put("z/big", bigPut)]);
      expect(new Uint8Array(await (await bucket.get("z/big"))!.arrayBuffer())).toEqual(bigPut);
    }
  });
});
