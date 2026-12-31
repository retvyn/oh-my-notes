import { DurableObject } from "cloudflare:workers";
import { P, type ChangedFile } from "../../shared/api";
import { BadObject, OBJECT_VERSION, decodeCommit, decodeTree, diff, encodeCommit, introduced, introducedRefs, isSealed, objectSha, parseEnvelope, type Item, type Kind } from "../../shared/objects";
import { closePair, listPairs, openPair, pairTables, postPair, readPair, type PairError } from "./keys";
import type { PairBox, PairBoxes, PairMessages } from "../../shared/api";
import { withObjects } from "./blobs";
import type { Env } from "./env";
import { quota as selfQuota, selfhost } from "./selfhost";
import { JOBS, jobTables, type JobName, type Step } from "./jobs";
import type { Zone } from "./zip";

export interface Small { sha: string; kind: Kind; bytes: ArrayBuffer }

export interface PathChange { path: string; sha: string | null; size: number }

export type Verified =
  | { ok: true; time: number; device_name: string; message: string; parent: string | null; changes: PathChange[]; bytes: number; files: number; sealed?: boolean }
  | { ok: false; code: "missing_objects" | "bad_object" | "upgrade_required"; message: string; missing?: string[] };

export const MAX_CHANGE_TREES = 400, MAX_CHANGES = 2000;
export const MAX_CHANGE_TREE_BYTES = 1024 * 1024;

export const DAY = 86_400_000;
export const GRACE = 7 * DAY;
export const BIG_REMOVAL = 8 * 1024 * 1024;

export const INLINE_BLOB = 64 * 1024;

export class Account extends DurableObject<Env> {
  sql: SqlStorage;
  gone = false;
  private running = false;
  private gcKnown = false;
  private inflight = new Map<string, number>();

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    withObjects(env);
    this.sql = ctx.storage.sql;
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS objects (
        sha TEXT PRIMARY KEY, kind TEXT NOT NULL, size INTEGER NOT NULL,
        state INTEGER NOT NULL,          -- 0 being uploaded, 1 stored
        bytes BLOB,                      -- trees, commits, chunk lists, and blobs up to INLINE_BLOB (the rest are in R2)
        created INTEGER NOT NULL);       -- written, or last confirmed present to a client
      CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v);
      CREATE TABLE IF NOT EXISTS jobs (name TEXT PRIMARY KEY, due INTEGER NOT NULL, state TEXT NOT NULL);`);
    const cols = new Set(this.sql.exec("PRAGMA table_info(objects)").toArray().map((r) => r.name as string));
    if (!cols.has("epoch")) this.sql.exec("ALTER TABLE objects ADD COLUMN epoch INTEGER; ALTER TABLE objects ADD COLUMN cur INTEGER;");
    this.sql.exec("CREATE INDEX IF NOT EXISTS objects_created ON objects(created)");
    jobTables(this.sql);
    pairTables(this.sql);
  }

  get x(): Env { return this.env; }
  exclusive<T>(f: () => Promise<T>): Promise<T> { return this.ctx.blockConcurrencyWhile(f); }

  get(k: string): any { return this.sql.exec("SELECT v FROM meta WHERE k = ?", k).toArray()[0]?.v ?? null; }
  set(k: string, v: unknown) { this.sql.exec("INSERT OR REPLACE INTO meta (k, v) VALUES (?, ?)", k, v); }

  quota(): number { return this.get("quota") ?? (selfhost(this.env) ? selfQuota(this.env) : P.quota_bytes); }
  setQuota(bytes: number) { this.set("quota", bytes); }

  used(): number { return this.sql.exec("SELECT COALESCE(SUM(size), 0) AS n FROM objects").one().n as number; }

  usage() {
    const used = this.used(), history = Math.min(used, this.get("history") ?? 0);
    return { current: used - history, history, quota: this.quota(), pending: Math.min(history, this.get("pending") ?? 0) };
  }

  private touch(shas: string[]) {
    if (!shas.length) return;
    const t = Date.now();
    this.sql.exec("UPDATE objects SET created = ? WHERE created < ? AND sha IN (SELECT value FROM json_each(?))", t, t - 60_000, JSON.stringify(shas));
  }

  private markLive(shas: string[]) {
    if (!shas.length) return;
    const t = Date.now();
    const stale = t - 60_000;
    const gcJob = this.job("gc");
    const activeEpoch = typeof gcJob?.state?.epoch === "number" ? (gcJob.state.epoch as number) : null;
    const jsonShas = JSON.stringify(shas);
    if (activeEpoch !== null) {
      this.sql.exec(
        "UPDATE objects SET epoch = ?, created = MAX(created, ?) WHERE (epoch IS NULL OR epoch != ? OR created < ?) AND sha IN (SELECT value FROM json_each(?))",
        activeEpoch,
        t,
        activeEpoch,
        stale,
        jsonShas,
      );
    } else {
      this.sql.exec(
        "UPDATE objects SET epoch = 0 WHERE epoch IS NULL AND sha IN (SELECT value FROM json_each(?))",
        jsonShas,
      );
      this.sql.exec(
        "UPDATE objects SET created = ? WHERE created < ? AND sha IN (SELECT value FROM json_each(?))",
        t,
        stale,
        jsonShas,
      );
    }
  }

  missing(shas: string[]): string[] {
    if (!shas.length) return [];
    const have = new Set<string>();
    for (const r of this.sql.exec("SELECT sha FROM objects WHERE state = 1 AND sha IN (SELECT value FROM json_each(?))", JSON.stringify(shas))) have.add(r.sha as string);
    this.touch([...have]);
    return shas.filter((s) => !have.has(s));
  }

  reserve(sha: string, size: number, extra = 0): "have" | "reserved" | "full" {
    const row = this.sql.exec("SELECT state FROM objects WHERE sha = ?", sha).toArray()[0];
    if (row) {
      this.touch([sha]);
      if (row.state === 1) return "have";
      this.inflight.set(sha, (this.inflight.get(sha) ?? 0) + 1);
      return "reserved";
    }
    if (this.used() + size > this.quota() + extra) return "full";
    this.sql.exec("INSERT INTO objects (sha, kind, size, state, created) VALUES (?, 'blob', ?, 0, ?)", sha, size, Date.now());
    this.inflight.set(sha, (this.inflight.get(sha) ?? 0) + 1);
    return "reserved";
  }

  stored(sha: string) {
    this.inflight.delete(sha);
    this.sql.exec("UPDATE objects SET state = 1 WHERE sha = ?", sha);
  }

  release(sha: string) {
    const n = (this.inflight.get(sha) ?? 1) - 1;
    if (n > 0) { this.inflight.set(sha, n); return; }
    this.inflight.delete(sha);
    this.sql.exec("DELETE FROM objects WHERE sha = ? AND state = 0", sha);
  }

  releaseMany(shas: string[]) { for (const s of shas) this.release(s); }

  putSmall(sha: string, kind: Kind, bytes: ArrayBuffer, extra = 0, limit = false): "have" | "stored" | "full" | "rate_limited" {
    if (this.sql.exec("SELECT 1 FROM objects WHERE sha = ? AND state = 1", sha).toArray().length) { this.touch([sha]); return "have"; }
    if (this.used() + bytes.byteLength > this.quota() + extra) return "full";
    if (limit && !this.take("upload", bytes.byteLength, P.upload_bytes_per_hour, 3_600_000)) return "rate_limited";
    this.inflight.delete(sha);
    this.sql.exec("INSERT OR REPLACE INTO objects (sha, kind, size, state, bytes, created) VALUES (?, ?, ?, 1, ?, ?)", sha, kind, bytes.byteLength, bytes, Date.now());
    return "stored";
  }

  accept(objs: { sha: string; kind: Kind; size: number; bytes?: ArrayBuffer }[], extra = 0): { ok: boolean; put: string[] } {
    const have = new Map<string, number>();
    if (objs.length) {
      for (const r of this.sql.exec("SELECT sha, state FROM objects WHERE sha IN (SELECT value FROM json_each(?))", JSON.stringify(objs.map((o) => o.sha)))) have.set(r.sha as string, r.state as number);
    }
    const fresh: typeof objs = [];
    const seen = new Set<string>();
    for (const o of objs) {
      if (have.has(o.sha) || seen.has(o.sha)) continue;
      seen.add(o.sha);
      fresh.push(o);
    }
    const adding = fresh.reduce((n, o) => n + o.size, 0);
    if (adding && this.used() + adding > this.quota() + extra) return { ok: false, put: [] };
    const t = Date.now();
    for (const o of fresh) {
      if (o.kind === "blob" && !o.bytes) this.sql.exec("INSERT INTO objects (sha, kind, size, state, created) VALUES (?, 'blob', ?, 0, ?)", o.sha, o.size, t);
      else this.sql.exec("INSERT INTO objects (sha, kind, size, state, bytes, created) VALUES (?, ?, ?, 1, ?, ?)", o.sha, o.kind, o.size, o.bytes!, t);
    }
    for (const o of objs) if (o.kind === "blob" && o.bytes && have.get(o.sha) === 0) {
      this.inflight.delete(o.sha);
      this.sql.exec("UPDATE objects SET state = 1, bytes = ? WHERE sha = ?", o.bytes, o.sha);
    }
    this.touch([...have.keys()]);
    const put = [...new Set(objs.filter((o) => o.kind === "blob" && !o.bytes && have.get(o.sha) !== 1).map((o) => o.sha))];
    for (const s of put) this.inflight.set(s, (this.inflight.get(s) ?? 0) + 1);
    return { ok: true, put };
  }

  storedMany(shas: string[]) { for (const s of shas) this.stored(s); }

  getSmall(shas: string[]): Small[] {
    if (!shas.length) return [];
    const out: Small[] = [];
    for (const r of this.sql.exec("SELECT sha, kind, bytes FROM objects WHERE state = 1 AND bytes IS NOT NULL AND sha IN (SELECT value FROM json_each(?))", JSON.stringify(shas)))
      out.push({ sha: r.sha as string, kind: r.kind as Kind, bytes: r.bytes as ArrayBuffer });
    return out;
  }

  getSmallNodes(shas: string[]): Small[] {
    if (!shas.length) return [];
    const out: Small[] = [];
    for (const r of this.sql.exec("SELECT sha, kind, bytes FROM objects WHERE state = 1 AND kind != 'blob' AND bytes IS NOT NULL AND sha IN (SELECT value FROM json_each(?))", JSON.stringify(shas)))
      out.push({ sha: r.sha as string, kind: r.kind as Kind, bytes: r.bytes as ArrayBuffer });
    return out;
  }

  kinds(shas: string[]): Record<string, Kind> {
    const out: Record<string, Kind> = {};
    if (!shas.length) return out;
    for (const r of this.sql.exec("SELECT sha, kind FROM objects WHERE state = 1 AND sha IN (SELECT value FROM json_each(?))", JSON.stringify(shas))) out[r.sha as string] = r.kind as Kind;
    return out;
  }

  small(sha: string, kind: Kind): Uint8Array | null {
    const r = this.sql.exec("SELECT bytes FROM objects WHERE sha = ? AND kind = ? AND state = 1 AND bytes IS NOT NULL", sha, kind).toArray()[0];
    return r ? new Uint8Array(r.bytes as ArrayBuffer) : null;
  }

  refsOf(sha: string): string[] | null {
    const r = this.sql.exec("SELECT kind, CASE WHEN kind = 'blob' THEN NULL ELSE bytes END AS bytes FROM objects WHERE sha = ? AND state = 1", sha).toArray()[0];
    if (!r) return null;
    if (r.kind === "blob" || !r.bytes) return [];
    const b = new Uint8Array(r.bytes as ArrayBuffer);
    return isSealed(b) ? parseEnvelope(b).refs : [];
  }

  sealedCommit(sha: string): boolean {
    const b = this.small(sha, "commit");
    return !!b && isSealed(b);
  }

  sizes(shas: string[]): Record<string, number> {
    const out: Record<string, number> = {};
    if (!shas.length) return out;
    for (const r of this.sql.exec("SELECT sha, size FROM objects WHERE state = 1 AND sha IN (SELECT value FROM json_each(?))", JSON.stringify(shas))) out[r.sha as string] = r.size as number;
    return out;
  }

  openPair(id: string, session: string): PairBox | PairError { return openPair(this.sql, id, session); }
  postPair(id: string, msg: string, session: string): PairMessages | PairError { return postPair(this.sql, id, msg, session); }
  readPair(id: string, after: number): PairMessages | PairError { return readPair(this.sql, id, after); }
  closePair(id: string, session: string) { closePair(this.sql, id, session); }
  listPairs(): PairBoxes { return listPairs(this.sql); }

  tree(sha: string): Item[] {
    const b = this.small(sha, "tree");
    if (!b) throw new Missing(sha);
    return decodeTree(b);
  }

  async verify(sha: string, expect: string | null, user?: string): Promise<Verified> {
    if (user) this.remember(user);
    const trees = new Map<string, Item[]>();
    const fetchTree = async (t: string): Promise<Item[]> => {
      let items = trees.get(t);
      if (!items) { items = this.tree(t); trees.set(t, items); }
      return items;
    };
    try {
      const cb = this.small(sha, "commit");
      if (!cb) return { ok: false, code: "missing_objects", message: "the commit isn't stored", missing: [sha] };
      if (isSealed(cb)) return this.verifySealed(sha, expect, user);
      const c = decodeCommit(cb);
      if (c.parent !== expect) return { ok: false, code: "bad_object", message: "the commit's parent isn't the expected head" };
      if (c.format > P.format) return { ok: false, code: "upgrade_required", message: "the folder's format is newer than the service's" };
      const pb = c.parent ? this.small(c.parent, "commit") : null;
      if (c.parent && !pb) return { ok: false, code: "bad_object", message: "the parent commit isn't stored" };
      const oldTree = pb ? decodeCommit(pb).tree : null;
      let need: [string, Kind][];
      try { need = await introduced(c.tree, oldTree, fetchTree); }
      catch (e) { if (e instanceof Missing) return { ok: false, code: "missing_objects", message: "a tree isn't stored", missing: [e.sha] }; throw e; }
      const missing = this.missing([...new Set(need.map(([s]) => s))]);
      if (missing.length) return { ok: false, code: "missing_objects", message: `${missing.length} objects aren't stored`, missing: missing.slice(0, 100) };
      const all = [...new Set([sha, ...need.map(([s]) => s)])];
      this.markLive(all);
      const d = await diff(oldTree, c.tree, fetchTree);
      if (c.parent && user && this.get("history") === null) await this.scheduleGc(user, 10 * 60_000);
      const changes = d.map(([path, , after]) => ({ path, sha: after?.sha ?? null, size: after?.size ?? 0 }));
      let bytes = 0, files = 0;
      for (const [, before, after] of d) { bytes += (after?.size ?? 0) - (before?.size ?? 0); files += (after ? 1 : 0) - (before ? 1 : 0); }
      if (this.get("dirty") !== 1) this.set("dirty", 1);
      if (user && bytes < -BIG_REMOVAL) await this.scheduleGc(user, 10 * 60_000);
      return { ok: true, time: c.time, device_name: c.device_name, message: c.message, parent: c.parent, changes, bytes, files };
    } catch (e) {
      if (e instanceof BadObject) return { ok: false, code: "bad_object", message: e.message };
      throw e;
    }
  }

  async verifySealedChain(commits: string[], expect: string | null, user?: string): Promise<{ ok: true; times: number[]; bytes: number[] } | Extract<Verified, { ok: false }>> {
    if (user) this.remember(user);
    const times: number[] = [], bytes: number[] = [];
    let prev = expect, curBytes = 0;
    for (const c of commits) {
      const cb = this.small(c, "commit");
      if (!cb) return { ok: false, code: "missing_objects", message: "the commit isn't stored", missing: [c] };
      if (!isSealed(cb)) return { ok: false, code: "bad_object", message: "an encrypted library's commits are encrypted" };
      const v = await this.verifySealed(c, prev, user);
      if (!v.ok) return v;
      curBytes = Math.max(0, curBytes + v.bytes);
      times.push(v.time);
      bytes.push(curBytes);
      prev = c;
    }
    return { ok: true, times, bytes };
  }

  private async verifySealed(sha: string, expect: string | null, user?: string): Promise<Verified> {
    const { added, missing, removed } = await introducedRefs(sha, expect, async (s) => this.refsOf(s), true);
    if (missing.length) return { ok: false, code: "missing_objects", message: `${missing.length} objects aren't stored`, missing: missing.slice(0, 100) };
    this.markLive(added);
    const sum = (shas: string[]) => shas.length ? (this.sql.exec("SELECT COALESCE(SUM(size), 0) AS n FROM objects WHERE sha IN (SELECT value FROM json_each(?))", JSON.stringify(shas)).one().n as number) : 0;
    const bytes = sum(added) - sum(removed);
    if (expect && user && this.get("history") === null) await this.scheduleGc(user, 10 * 60_000);
    if (this.get("dirty") !== 1) this.set("dirty", 1);
    if (user && bytes < -BIG_REMOVAL) await this.scheduleGc(user, 10 * 60_000);
    return { ok: true, time: Date.now(), device_name: "", message: "", parent: expect, changes: [], bytes, files: 0, sealed: true };
  }

  async changesSealed(from: string | null, to: string): Promise<{ objects: Small[]; blobs: string[] }> {
    const { added } = await introducedRefs(to, from, async (s) => this.refsOf(s));
    const nodes = this.getSmallNodes(added);
    nodes.sort((a, b) => (a.sha === to ? -1 : b.sha === to ? 1 : a.bytes.byteLength - b.bytes.byteLength));
    const objects: Small[] = [];
    let size = 0;
    for (const o of nodes) { if (o.sha !== to && size + o.bytes.byteLength > MAX_CHANGE_TREE_BYTES) continue; size += o.bytes.byteLength; objects.push(o); }
    const kinds = this.kinds(added);
    return { objects, blobs: added.filter((s) => kinds[s] === "blob") };
  }

  async changes(from: string | null, to: string | null): Promise<{ changes: ChangedFile[] | null; objects: Small[] }> {
    const none = { changes: null, objects: [] };
    const commitOf = (c: string | null): Uint8Array | null | undefined => c === null ? null : this.small(c, "commit") ?? undefined;
    const read = new Map<string, Item[]>();
    const bytes = new Map<string, Uint8Array>();
    const fetch = async (t: string): Promise<Item[]> => {
      let items = read.get(t);
      if (items) return items;
      if (read.size >= MAX_CHANGE_TREES) throw new TooBig();
      const b = this.small(t, "tree");
      if (!b) throw new Missing(t);
      items = decodeTree(b);
      read.set(t, items); bytes.set(t, b);
      return items;
    };
    try {
      const ca = commitOf(from), cb = commitOf(to);
      if (ca === undefined || cb === undefined) return none;
      const a = ca ? decodeCommit(ca).tree : null, b = cb ? decodeCommit(cb).tree : null;
      const d = await diff(a, b, fetch);
      if (d.length > MAX_CHANGES) return none;
      const changes = d.map(([path, x, y]) => ({ path, before: x?.sha ?? null, sha: y?.sha ?? null, size: y?.size ?? 0, ...(y?.chunks ? { chunks: y.chunks } : {}) }));
      const objects: Small[] = [];
      if (cb && to) {
        objects.push({ sha: to, kind: "commit", bytes: cb.slice().buffer as ArrayBuffer });
        let size = cb.length;
        for (const [sha, kind] of b ? await introduced(b, a, fetch) : []) {
          const t = bytes.get(sha);
          if (kind !== "tree" || !t || size + t.length > MAX_CHANGE_TREE_BYTES) continue;
          size += t.length;
          objects.push({ sha, kind, bytes: t.slice().buffer as ArrayBuffer });
        }
      }
      return { changes, objects };
    } catch (e) {
      if (e instanceof TooBig || e instanceof Missing || e instanceof BadObject) return none;
      throw e;
    }
  }

  async restoreCommit(target: string, parent: string | null, device: string, deviceName: string): Promise<{ ok: true; sha: string | null } | { ok: false; code: "not_found" | "bad_object"; message: string }> {
    const tb = this.small(target, "commit");
    if (!tb) return { ok: false, code: "not_found", message: "that version isn't stored" };
    if (isSealed(tb)) return { ok: false, code: "bad_object", message: "an encrypted library is restored by a device" };
    try {
      const t = decodeCommit(tb);
      if (parent) {
        const pb = this.small(parent, "commit");
        if (pb && decodeCommit(pb).tree === t.tree) return { ok: true, sha: null };
      }
      const bytes = encodeCommit({ v: OBJECT_VERSION, tree: t.tree, parent, device, device_name: deviceName, time: Date.now(), message: `Restored the version of ${new Date(t.time).toISOString()}`, enc: t.enc, format: t.format, app: "ohmynote-cloud" });
      const sha = await objectSha("commit", bytes);
      this.sql.exec("INSERT OR IGNORE INTO objects (sha, kind, size, state, bytes, created) VALUES (?, 'commit', ?, 1, ?, ?)", sha, bytes.length, bytes, Date.now());
      this.touch([t.tree]);
      return { ok: true, sha };
    } catch (e) {
      if (e instanceof BadObject) return { ok: false, code: "bad_object", message: e.message };
      throw e;
    }
  }

  take(name: string, cost: number, capacity: number, periodMs: number): boolean {
    const t = Date.now();
    let b = this.buckets.get(name);
    if (!b) {
      const [tokens, at] = (this.get(`bucket:${name}`) as string | null)?.split(":").map(Number) ?? [capacity, t];
      b = { tokens, at, saved: t };
      this.buckets.set(name, b);
    }
    b.tokens = Math.min(capacity, b.tokens + ((t - b.at) / periodMs) * capacity);
    b.at = t;
    const ok = b.tokens >= cost;
    if (ok) b.tokens -= cost;
    if (t - b.saved >= 60_000) { this.set(`bucket:${name}`, `${b.tokens}:${t}`); b.saved = t; }
    return ok;
  }
  private buckets = new Map<string, { tokens: number; at: number; saved: number }>();

  remember(user: string) {
    if (this.gone) return;
    if (this.get("user") === null) this.set("user", user);
    if (!this.gcKnown) {
      this.gcKnown = true;
      if (!this.job("gc")) { this.putJob("gc", Date.now() + DAY, { phase: "start" }); void this.schedule(); }
    }
  }

  job(name: JobName): { due: number; state: any } | null {
    const r = this.sql.exec("SELECT due, state FROM jobs WHERE name = ?", name).toArray()[0];
    return r ? { due: r.due as number, state: JSON.parse(r.state as string) } : null;
  }
  putJob(name: JobName, due: number, state: unknown) { this.sql.exec("INSERT OR REPLACE INTO jobs (name, due, state) VALUES (?, ?, ?)", name, due, JSON.stringify(state)); }
  dropJob(name: JobName) { this.sql.exec("DELETE FROM jobs WHERE name = ?", name); }
  jobs(): { name: string; due: number; state: any }[] { return this.gone ? [] : this.sql.exec("SELECT name, due, state FROM jobs").toArray().map((r) => ({ name: r.name as string, due: r.due as number, state: JSON.parse(r.state as string) })); }

  async schedule() {
    if (this.gone) return;
    const r = this.sql.exec("SELECT MIN(due) AS due FROM jobs").one().due as number | null;
    if (r === null) await this.ctx.storage.deleteAlarm();
    else {
      const at = Math.max(r, Date.now());
      if ((await this.ctx.storage.getAlarm()) !== at || r < Date.now()) await this.ctx.storage.setAlarm(at);
    }
  }

  async scheduleGc(user: string, delayMs = 0, dirty = false, release = false, pending = false) {
    if (this.gone) return;
    this.remember(user);
    if (dirty || release || pending) this.set("dirty", 1);
    if (release || pending) this.set("release", 1);
    if (pending) this.set("release_pending", 1);
    const j = this.job("gc");
    const due = Date.now() + delayMs;
    if (!j) this.putJob("gc", due, { phase: "start" });
    else if (j.state.phase === "start" && j.due > due) this.putJob("gc", due, j.state);
    await this.schedule();
  }

  async refused(user: string) {
    if (this.gone) return;
    const t = Date.now();
    if (t - (this.get("refused_at") ?? 0) < 3_600_000) return;
    this.set("refused_at", t);
    await this.scheduleGc(user, 0, true);
  }

  forget(lib: string, entries: { path: string; sha: string }[]) {
    if (this.gone) return;
    const t = Date.now();
    for (const e of entries) this.sql.exec("INSERT OR REPLACE INTO gc_forget (lib, path, sha, at) VALUES (?, ?, ?, ?)", lib, e.path, e.sha, t);
  }

  async startPurge(user: string) {
    if (this.gone) return;
    this.remember(user);
    if (!this.job("purge")) this.putJob("purge", Date.now(), { phase: "start" });
    await this.schedule();
  }

  async startExport(user: string, id: string, history: boolean, tz: Zone = null): Promise<boolean> {
    if (this.gone) return false;
    this.remember(user);
    if (this.job("purge") || this.job("export")) return false;
    this.putJob("export", Date.now(), { phase: "start", id, history, tz, key: `exports/${user}/${id}.zip` });
    await this.schedule();
    return true;
  }

  async dropLibraries(user: string, ids: string[], now = false) {
    if (this.gone) return;
    this.remember(user);
    if (this.job("purge")) return;
    const j = this.job("drop");
    const libs = [...new Set([...(j?.state.libs ?? []), ...ids])];
    const at = [...new Set([...(j?.state.now ?? []), ...(now ? ids : [])])];
    this.putJob("drop", Date.now(), { libs, now: at });
    await this.schedule();
  }

  async alarm() {
    if (this.gone) return;
    if (this.running) { await this.ctx.storage.setAlarm(Date.now() + 1000); return; }
    const user = this.get("user") as string | null;
    if (!user) return;
    this.running = true;
    try {
      const t = Date.now();
      const due = new Map(this.sql.exec("SELECT name, due, state FROM jobs WHERE due <= ?", t).toArray().map((r) => [r.name as JobName, JSON.parse(r.state as string)]));
      const name = (Object.keys(JOBS) as JobName[]).find((n) => due.has(n));
      if (name) {
        const state = due.get(name);
        let next: Step;
        try { next = await JOBS[name](this, user, state); }
        catch (e) {
          console.error(`job ${name}`, e);
          if (this.gone) return;
          const errors = (state.errors ?? 0) + 1;
          next = errors >= 8 && name === "export" ? await JOBS.export(this, user, { ...state, phase: "fail" }) : { state: { ...state, errors }, due: t + Math.min(3_600_000, 15_000 * 2 ** errors) };
        }
        if (this.gone) return;
        if (next === "gone") { await this.wipe(); return; }
        if (next === null) this.dropJob(name);
        else this.putJob(name, next.due ?? Date.now(), next.state);
      }
    } finally { this.running = false; }
    await this.schedule();
  }

  private async wipe() {
    this.gone = true;
    await this.ctx.storage.deleteAlarm();
    await this.ctx.storage.deleteAll();
  }

  count(table: string): number { return this.gone ? 0 : this.sql.exec(`SELECT COUNT(*) AS n FROM ${table.replace(/\W/g, "")}`).one().n as number; }
}

export class Missing extends Error { constructor(public sha: string) { super(sha); } }
class TooBig extends Error {}
