import { DurableObject } from "cloudflare:workers";
import { CAPS_CHANGES, CAPS_PEERS, P, type Fed, type Head, type Live, type LogEntry } from "../../shared/api";
import type { Env } from "./env";
import type { PathChange } from "./account";
import { pull } from "./pull";
import * as versions from "./versions";

export type Moved =
  | { ok: true; head: Head; entry: LogEntry; changes: PathChange[]; bytes: number; files: number }
  | { ok: false; code: "head_moved" | "missing_objects" | "bad_object" | "upgrade_required" | "rate_limited" | "not_found"; message: string; head?: Head; missing?: string[]; retry_after?: number };

export interface Thinned { head: string | null; retained: string[]; recent: string[]; seq: number; removed: number[] }

const LIVE_INLINE_BYTES = 256 * 1024, LIVE_MAX_BYTES = 1000 * 1024;

const HOUR = 3_600_000, DAY = 24 * HOUR;

export function thin(rows: { seq: number; at: number }[], now: number): { keep: number[]; drop: number[] } {
  const keep: number[] = [], drop: number[] = [];
  const seen = new Set<string>();
  rows.forEach((r, i) => {
    let bucket: string | null = null;
    if (i > 0 && r.at < now - 30 * DAY) bucket = r.at < now - 365 * DAY ? `d${Math.floor(r.at / DAY)}` : `h${Math.floor(r.at / HOUR)}`;
    if (bucket === null || !seen.has(bucket)) { if (bucket) seen.add(bucket); keep.push(r.seq); }
    else drop.push(r.seq);
  });
  return { keep, drop };
}

export class Library extends DurableObject<Env> {
  sql: SqlStorage;
  private gone = false;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.sql = ctx.storage.sql;
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS log (
        seq INTEGER PRIMARY KEY, commit_sha TEXT NOT NULL, parent TEXT, time INTEGER NOT NULL,
        device_name TEXT NOT NULL, message TEXT NOT NULL, device TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v);`);
    const cols = new Set(this.sql.exec("PRAGMA table_info(log)").toArray().map((r) => r.name as string));
    if (!cols.has("bytes")) this.sql.exec("ALTER TABLE log ADD COLUMN bytes INTEGER NOT NULL DEFAULT 0; ALTER TABLE log ADD COLUMN files INTEGER NOT NULL DEFAULT 0;");
    this.sql.exec("CREATE INDEX IF NOT EXISTS log_commit ON log(commit_sha)");
    versions.create(this.sql);
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair(JSON.stringify({ type: "ping" }), JSON.stringify({ type: "pong" })));
  }

  private async ready(lib: string) {
    if (this.indexed || this.gone) return;
    if (this.get("versions") === 1) { this.indexed = true; return; }
    await this.ctx.blockConcurrencyWhile(async () => {
      if (this.get("versions") === 1) return;
      let after: [string, number] = ["", -1];
      for (;;) {
        const rows = (await this.env.DB.prepare("SELECT path, seq, commit_sha, sha, size, time, device_name FROM file_versions WHERE library_id = ? AND (path, seq) > (?, ?) ORDER BY path, seq LIMIT 5000")
          .bind(lib, after[0], after[1]).all<any>()).results;
        for (const r of rows) this.sql.exec("INSERT OR IGNORE INTO file_versions (path, seq, commit_sha, sha, size, time, device_name) VALUES (?, ?, ?, ?, ?, ?, ?)", r.path, r.seq, r.commit_sha, r.sha, r.size, r.time, r.device_name);
        if (rows.length < 5000) break;
        after = [rows[rows.length - 1].path, rows[rows.length - 1].seq];
      }
      this.set("versions", 1);
    });
    this.indexed = true;
  }
  private indexed = false;

  private get(k: string): any { return this.sql.exec("SELECT v FROM meta WHERE k = ?", k).toArray()[0]?.v ?? null; }
  private set(k: string, v: unknown) { this.sql.exec("INSERT OR REPLACE INTO meta (k, v) VALUES (?, ?)", k, v); }

  head(): Head {
    if (this.gone) return { commit: null, seq: 0 };
    const r = this.sql.exec("SELECT seq, commit_sha FROM log ORDER BY seq DESC LIMIT 1").toArray()[0];
    return r ? { commit: r.commit_sha as string, seq: r.seq as number } : { commit: null, seq: 0 };
  }

  private owns(user: string): boolean {
    const owner = this.get("user");
    return owner === null || owner === user;
  }

  private sameMove(expect: string | null, commit: string): Extract<Moved, { ok: true }> | null {
    if (!commit) return null;
    const r = this.sql.exec("SELECT seq, commit_sha, parent, time, device_name, message, bytes, files FROM log ORDER BY seq DESC LIMIT 1").toArray()[0];
    if (!r || r.commit_sha !== commit || r.parent !== expect) return null;
    const head: Head = { commit: r.commit_sha as string, seq: r.seq as number };
    return {
      ok: true,
      head,
      entry: { seq: head.seq, commit, parent: r.parent as string | null, time: r.time as number, device_name: r.device_name as string, message: r.message as string },
      changes: [],
      bytes: r.bytes as number,
      files: r.files as number,
    };
  }

  async move(lib: string, user: string, expect: string | null, commit: string, device: string, enc = "none"): Promise<Moved> {
    if (this.gone) return { ok: false, code: "not_found", message: "no such library" };
    await this.ready(lib);
    if (!this.owns(user)) return { ok: false, code: "bad_object", message: "not this account's library" };
    if (this.get("user") === null) this.set("user", user);
    const head = this.head();
    if (head.commit !== expect) {
      const same = this.sameMove(expect, commit);
      if (same) return same;
      return { ok: false, code: "head_moved", message: "another device synced first", head };
    }
    const since = Date.now() - P.commit_window_seconds * 1000;
    const recent = this.sql.exec("SELECT COUNT(*) AS n, MIN(at) AS first FROM log WHERE at > ?", since).one();
    if ((recent.n as number) >= P.commits_per_window) {
      const wait = Math.max(1, Math.ceil(((recent.first as number) - since) / 1000));
      return { ok: false, code: "rate_limited", message: "too many changes at once", retry_after: wait };
    }
    const account = this.env.ACCOUNT.get(this.env.ACCOUNT.idFromName(user));
    const v = await account.verify(commit, expect, user);
    if (!v.ok) return { ok: false, code: v.code, message: v.message, missing: v.missing };
    const x1 = enc === "x1" || this.get("enc") === "x1";
    if (!!v.sealed !== x1) return { ok: false, code: "bad_object", message: x1 ? "this library is end-to-end encrypted" : "this library isn't end-to-end encrypted" };
    const now = this.head();
    if (now.commit !== expect) {
      const same = this.sameMove(expect, commit);
      if (same) return same;
      return { ok: false, code: "head_moved", message: "another device synced first", head: now };
    }
    const prev = this.sql.exec("SELECT bytes, files FROM log WHERE seq = ?", now.seq).toArray()[0];
    const bytes = Math.max(0, ((prev?.bytes as number) ?? 0) + v.bytes), files = Math.max(0, ((prev?.files as number) ?? 0) + v.files);
    const seq = now.seq + 1;
    this.sql.exec("INSERT INTO log (seq, commit_sha, parent, time, device_name, message, device, at, bytes, files) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
      seq, commit, v.parent, v.time, v.device_name, v.message, device, Date.now(), bytes, files);
    versions.record(this.sql, seq, commit, v.time, v.device_name, v.changes);
    const moved: Head = { commit, seq };
    const msg = JSON.stringify({ type: "head", ...moved } satisfies Live), fed: WebSocket[] = [];
    for (const ws of this.ctx.getWebSockets()) {
      const tags = this.ctx.getTags(ws);
      if (tags.includes(`device:${device}`)) continue;
      if (tags.includes(`caps:${CAPS_CHANGES}`)) { fed.push(ws); continue; }
      try { ws.send(msg); } catch { }
    }
    if (fed.length) this.ctx.waitUntil(this.feed(fed, account, user, moved, v.parent, msg));
    return { ok: true, head: moved, entry: { seq, commit, parent: v.parent, time: v.time, device_name: v.device_name, message: v.message }, changes: v.changes, bytes, files };
  }

  async encrypt(lib: string, user: string, expect: string | null, commits: string[], device: string, times: number[] = []): Promise<Moved | { ok: true; head: Head; dropped: number; bytes: number }> {
    if (this.gone) return { ok: false, code: "not_found", message: "no such library" };
    await this.ready(lib);
    if (!this.owns(user)) return { ok: false, code: "bad_object", message: "not this account's library" };
    const want = commits.length ? commits[commits.length - 1] : null;
    if (this.get("enc") === "x1") {
      const head = this.head();
      if (want === head.commit && (head.commit === null || expect !== head.commit)) {
        const b = (this.sql.exec("SELECT bytes FROM log WHERE seq = ?", head.seq).toArray()[0]?.bytes as number | undefined) ?? 0;
        return { ok: true, head, dropped: 0, bytes: b };
      }
      return { ok: false, code: "bad_object", message: "this library is encrypted already" };
    }
    if (this.get("user") === null) this.set("user", user);
    const head = this.head();
    if (head.commit !== expect) return { ok: false, code: "head_moved", message: "another device synced first", head };
    const account = this.env.ACCOUNT.get(this.env.ACCOUNT.idFromName(user));
    const v = await account.verifySealedChain(commits, null, user);
    if (!v.ok) return { ok: false, code: v.code, message: v.message, missing: v.missing };
    if (this.get("enc") === "x1") {
      const cur = this.head();
      if (want === cur.commit && (cur.commit === null || expect !== cur.commit)) {
        const b = (this.sql.exec("SELECT bytes FROM log WHERE seq = ?", cur.seq).toArray()[0]?.bytes as number | undefined) ?? 0;
        return { ok: true, head: cur, dropped: 0, bytes: b };
      }
      return { ok: false, code: "bad_object", message: "this library is encrypted already" };
    }
    const checked = commits.map((commit, i) => ({ commit, time: v.times[i], bytes: v.bytes[i], parent: i ? commits[i - 1] : null }));
    const prev: string | null = commits.length ? commits[commits.length - 1] : null;
    const now = this.head();
    if (now.commit !== expect) return { ok: false, code: "head_moved", message: "another device synced first", head: now };
    const old = this.sql.exec("SELECT seq FROM log").toArray().map((r) => r.seq as number);
    let seq = now.seq;
    const t = Date.now();
    const at = (i: number) => { const x = times[i]; return Number.isFinite(x) && x > 0 && x <= t ? x : t; };
    checked.forEach((c, i) => this.sql.exec("INSERT INTO log (seq, commit_sha, parent, time, device_name, message, device, at, bytes, files) VALUES (?, ?, ?, ?, '', '', ?, ?, ?, 0)", ++seq, c.commit, c.parent, c.time, device, at(i), c.bytes));
    if (old.length) this.sql.exec("DELETE FROM log WHERE seq IN (SELECT value FROM json_each(?))", JSON.stringify(old));
    this.sql.exec("DELETE FROM file_versions");
    this.set("enc", "x1");
    const moved: Head = { commit: prev, seq };
    const msg = JSON.stringify({ type: "head", ...moved } satisfies Live);
    for (const ws of this.ctx.getWebSockets()) try { ws.send(msg); } catch { }
    return { ok: true, head: moved, dropped: old.length, bytes: checked.length ? checked[checked.length - 1].bytes : 0 };
  }

  private async feed(to: WebSocket[], account: DurableObjectStub<import("./account").Account>, user: string, moved: Head, from: string | null, plain: string) {
    let out: Uint8Array | string = plain;
    try {
      const b = await pull(this.env, user, account, moved, from, moved.commit, LIVE_INLINE_BYTES, { from } satisfies Partial<Fed>);
      if (b.length <= LIVE_MAX_BYTES) out = b;
    } catch { }
    for (const ws of to) try { ws.send(out); } catch { }
  }

  async restore(lib: string, user: string, commit: string, device: string, deviceName: string): Promise<Moved | { ok: true; head: Head; unchanged: true }> {
    if (this.gone || this.get("user") === null || !this.owns(user)) return { ok: false, code: "not_found", message: "no such library" };
    if (!this.sql.exec("SELECT 1 FROM log WHERE commit_sha = ? LIMIT 1", commit).toArray().length)
      return { ok: false, code: "not_found", message: "that version isn't in this library's history" };
    const head = this.head();
    const account = this.env.ACCOUNT.get(this.env.ACCOUNT.idFromName(user));
    const made = await account.restoreCommit(commit, head.commit, device, deviceName);
    if (!made.ok) return { ok: false, code: made.code, message: made.message };
    if (made.sha === null) return { ok: true, head, unchanged: true };
    return this.move(lib, user, head.commit, made.sha, device);
  }

  log(before: number, limit: number): LogEntry[] {
    if (this.gone) return [];
    return this.sql.exec("SELECT seq, commit_sha, parent, time, device_name, message FROM log WHERE seq < ? ORDER BY seq DESC LIMIT ?", before, limit)
      .toArray().map((r) => ({ seq: r.seq as number, commit: r.commit_sha as string, parent: r.parent as string | null, time: r.time as number, device_name: r.device_name as string, message: r.message as string }));
  }

  commits(user: string): { commit: string; time: number }[] {
    if (this.gone || !this.owns(user)) return [];
    return this.sql.exec("SELECT commit_sha, time FROM log ORDER BY seq").toArray().map((r) => ({ commit: r.commit_sha as string, time: r.time as number }));
  }

  async thin(lib: string, user: string, now: number, since = now): Promise<Thinned> {
    if (this.gone || !this.owns(user)) return { head: null, retained: [], recent: [], seq: 0, removed: [] };
    await this.ready(lib);
    const rows = this.sql.exec("SELECT seq, at FROM log ORDER BY seq DESC").toArray() as { seq: number; at: number }[];
    const { drop } = thin(rows, now);
    if (drop.length) this.sql.exec("DELETE FROM log WHERE seq IN (SELECT value FROM json_each(?))", JSON.stringify(drop));
    versions.dropSeqs(this.sql, drop);
    const left = this.sql.exec("SELECT seq, commit_sha, at FROM log ORDER BY seq DESC").toArray();
    const retained = left.map((r) => r.commit_sha as string);
    const before = left.findIndex((r) => (r.at as number) < since);
    const recent = before < 0 ? retained : retained.slice(0, before + 1);
    return { head: retained[0] ?? null, retained, recent, seq: (left[0]?.seq as number) ?? 0, removed: drop };
  }

  async clearHistory(lib: string, user: string, before?: number): Promise<{ head: string | null; removed: number[]; kept: number }> {
    if (this.gone || !this.owns(user)) return { head: null, removed: [], kept: 0 };
    await this.ready(lib);
    const top = this.sql.exec("SELECT seq, commit_sha FROM log ORDER BY seq DESC LIMIT 1").toArray()[0];
    if (!top) return { head: null, removed: [], kept: 0 };
    const cut = before ?? Number.MAX_SAFE_INTEGER;
    const removed = this.sql.exec("SELECT seq FROM log WHERE seq < ? AND at < ?", top.seq, cut).toArray().map((r) => r.seq as number);
    this.sql.exec("DELETE FROM log WHERE seq < ? AND at < ?", top.seq, cut);
    const last = removed.length ? Math.max(...removed) : 0;
    const kept = (this.sql.exec("SELECT MIN(seq) AS s FROM log WHERE seq > ?", last).one().s as number | null) ?? (top.seq as number);
    if (removed.length) versions.cleared(this.sql, last, kept);
    return { head: top.commit_sha as string, removed, kept };
  }

  cuts(times: number[]): { b: number; r: number }[] {
    if (this.gone) return times.map(() => ({ b: 0, r: 0 }));
    const top = (this.sql.exec("SELECT MAX(seq) AS s FROM log").one().s as number | null) ?? 0;
    return times.map((t) => {
      const b = (this.sql.exec("SELECT MAX(seq) AS s FROM log WHERE seq < ? AND at < ?", top, t).one().s as number | null) ?? 0;
      const r = (this.sql.exec("SELECT MIN(seq) AS s FROM log WHERE seq > ?", b).one().s as number | null) ?? top;
      return { b, r };
    });
  }

  async history(lib: string, user: string, path: string) {
    if (this.gone || !this.owns(user)) return [];
    await this.ready(lib);
    return versions.history(this.sql, path);
  }

  async space(lib: string, user: string, deleted: boolean) {
    if (this.gone) return versions.none();
    await this.ready(lib);
    if (!this.owns(user)) return versions.none();
    const t = Date.now();
    return versions.space(this.sql, deleted ? [] : this.cuts([t - 7 * DAY, t - 30 * DAY, t - 90 * DAY]));
  }

  async files(lib: string, user: string, q: Record<string, string | null>) {
    if (this.gone) return { total: 0, items: [] };
    await this.ready(lib);
    if (!this.owns(user)) return { total: 0, items: [] };
    return versions.files(this.sql, q);
  }

  async clearFiles(lib: string, user: string, b: { paths: string[]; deleted: boolean; internal: boolean }) {
    if (this.gone || !this.owns(user)) return [];
    await this.ready(lib);
    return versions.clearFiles(this.sql, b);
  }

  async expire(lib: string, user: string, paths: { path: string; seq: number }[]) {
    if (this.gone || !this.owns(user)) return;
    await this.ready(lib);
    versions.expire(this.sql, paths);
  }

  async purge(user: string): Promise<boolean> {
    if (!this.gone && !this.owns(user)) return false;
    for (const ws of this.ctx.getWebSockets()) { try { ws.close(4410, "deleted"); } catch { } }
    await this.ctx.storage.deleteAlarm();
    await this.ctx.storage.deleteAll();
    this.gone = true;
    return true;
  }

  signedOut(sessions: string[]) {
    const tags = new Set(sessions.map((s) => `session:${s}`));
    for (const ws of this.ctx.getWebSockets()) {
      if (this.ctx.getTags(ws).some((t) => tags.has(t))) try { ws.close(4401, "signed out"); } catch { }
    }
  }

  async fetch(req: Request): Promise<Response> {
    if (req.headers.get("Upgrade")?.toLowerCase() !== "websocket") return new Response("expected a WebSocket", { status: 426 });
    const q = new URL(req.url).searchParams;
    const [client, server] = Object.values(new WebSocketPair());
    const caps = (q.get("caps") ?? "").split(",").filter((c) => c === CAPS_CHANGES || c === CAPS_PEERS).map((c) => `caps:${c}`);
    this.ctx.acceptWebSocket(server, [`device:${q.get("device") ?? ""}`, `session:${q.get("session") ?? ""}`, ...caps]);
    server.send(JSON.stringify({ type: "head", ...this.head() } satisfies Live));
    this.peers();
    const sub = (req.headers.get("Sec-WebSocket-Protocol") ?? "").split(",").map((x) => x.trim()).includes("omn");
    return new Response(null, { status: 101, webSocket: client, ...(sub ? { headers: { "Sec-WebSocket-Protocol": "omn" } } : {}) });
  }

  async webSocketMessage(ws: WebSocket, m: string | ArrayBuffer) {
    if (m === JSON.stringify({ type: "ping" })) ws.send(JSON.stringify({ type: "pong" }));
  }

  async webSocketClose(ws: WebSocket, code: number) { try { ws.close(code, "bye"); } catch { } this.peers(ws); }

  private peers(gone?: WebSocket) {
    const open = this.ctx.getWebSockets().filter((ws) => ws !== gone && ws.readyState !== WebSocket.CLOSING && ws.readyState !== WebSocket.CLOSED);
    const device = (ws: WebSocket) => this.ctx.getTags(ws).find((t) => t.startsWith("device:")) ?? "";
    const all = new Set(open.map(device));
    for (const ws of open) {
      if (!this.ctx.getTags(ws).includes(`caps:${CAPS_PEERS}`)) continue;
      const devices = all.size - (all.has(device(ws)) ? 1 : 0);
      try { ws.send(JSON.stringify({ type: "peers", devices } satisfies Live)); } catch { }
    }
  }
}
