import type { Amount, LibrarySpace, SpaceFiles, SpaceSort, SpaceType, SpaceView } from "../../shared/api";

export interface Version { path: string; sha: string | null; size: number }

export function create(sql: SqlStorage) {
  sql.exec(`CREATE TABLE IF NOT EXISTS file_versions (
      path TEXT NOT NULL, seq INTEGER NOT NULL, commit_sha TEXT NOT NULL,
      sha TEXT,                        -- NULL: removed
      size INTEGER NOT NULL DEFAULT 0, time INTEGER NOT NULL, device_name TEXT NOT NULL DEFAULT '',
      PRIMARY KEY (path, seq)) WITHOUT ROWID`);
}

export function record(sql: SqlStorage, seq: number, commit: string, time: number, deviceName: string, changes: Version[]) {
  for (const c of changes) {
    const prev = sql.exec("SELECT sha FROM file_versions WHERE path = ? ORDER BY seq DESC LIMIT 1", c.path).toArray()[0];
    if (prev ? prev.sha === c.sha : c.sha === null) continue;
    sql.exec("INSERT OR IGNORE INTO file_versions (path, seq, commit_sha, sha, size, time, device_name) VALUES (?, ?, ?, ?, ?, ?, ?)", c.path, seq, commit, c.sha, c.size, time, deviceName);
  }
}

export function history(sql: SqlStorage, path: string) {
  const rows = sql.exec("SELECT commit_sha, sha, size, time, device_name FROM file_versions WHERE path = ? ORDER BY seq DESC LIMIT 501", path).toArray()
    .map((v) => ({ commit: v.commit_sha as string, sha: v.sha as string | null, size: v.size as number, time: v.time as number, device_name: v.device_name as string }));
  return rows.filter((v, i) => i + 1 >= rows.length ? i < 500 : rows[i + 1].sha !== v.sha);
}

const LAST = "WITH last AS (SELECT path, sha, size, MAX(seq) AS seq FROM file_versions GROUP BY path)";
const OLD = `${LAST}, cur AS (SELECT sha FROM last WHERE sha IS NOT NULL),
  old AS (SELECT DISTINCT path, sha, size FROM file_versions WHERE sha IS NOT NULL AND sha NOT IN (SELECT sha FROM cur))`;
const KIND = `CASE WHEN path LIKE '.ohmynote/trash/%' THEN 'trash' WHEN path LIKE '.ohmynote/%' THEN 'other'
  WHEN path LIKE '.assets/%' OR path LIKE '%/.assets/%' OR ${["png", "jpg", "jpeg", "gif", "webp", "bmp", "pdf"].map((e) => `lower(path) LIKE '%.${e}'`).join(" OR ")} THEN 'attachments' ELSE 'documents' END`;
const LARGEST = 20;
const ext = (es: string[]) => es.map((e) => `lower(path) LIKE '%.${e}'`).join(" OR ");
const IN_ASSETS = "(path LIKE '.assets/%' OR path LIKE '%/.assets/%')";
const TYPE = `CASE WHEN path LIKE '.ohmynote/trash/%' THEN 'trash' WHEN path LIKE '.ohmynote/%' THEN 'internal'
  WHEN lower(path) LIKE '%.sqlite' THEN 'tables'
  WHEN ${ext(["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "heic", "avif", "tif", "tiff"])} THEN 'pictures'
  WHEN NOT ${IN_ASSETS} AND (${ext(["xml", "md", "markdown", "mdown", "mdx", "excalidraw"])}) THEN 'documents' ELSE 'files' END`;
const SUPERSEDED = "(f.sha IS NULL OR EXISTS (SELECT 1 FROM file_versions g WHERE g.path = f.path AND g.seq > f.seq))";
const USER_PATH = "path NOT LIKE '.ohmynote/%'";
const INTERNAL = "(path LIKE '.ohmynote/%' AND path NOT LIKE '.ohmynote/trash/%')";

const all = (sql: SqlStorage, q: string, ...args: unknown[]) => sql.exec(q, ...args).toArray() as any[];
const one = (sql: SqlStorage, q: string, ...args: unknown[]) => (sql.exec(q, ...args).toArray()[0] ?? {}) as any;

function age(sql: SqlStorage, b: number, r: number): number {
  if (b <= 0) return 0;
  return one(sql, `WITH gone AS (SELECT f.sha, f.size FROM file_versions f WHERE f.seq <= ?1 AND f.sha IS NOT NULL
      AND EXISTS (SELECT 1 FROM file_versions g WHERE g.path = f.path AND g.seq > f.seq AND g.seq <= ?2)),
    stay AS (SELECT f.sha FROM file_versions f WHERE f.sha IS NOT NULL AND (f.seq > ?1
      OR NOT EXISTS (SELECT 1 FROM file_versions g WHERE g.path = f.path AND g.seq > f.seq AND g.seq <= ?2)))
    SELECT COALESCE(SUM(size), 0) AS bytes FROM (SELECT sha, MAX(size) AS size FROM gone WHERE sha NOT IN (SELECT sha FROM stay) GROUP BY sha)`, b, r).bytes ?? 0;
}

export function space(sql: SqlStorage, cuts: { b: number; r: number }[]): Omit<LibrarySpace, "id" | "name" | "deleted"> {
  const zero = (): Amount => ({ bytes: 0, files: 0 });
  const k = { documents: zero(), attachments: zero(), trash: zero(), other: zero() };
  for (const r of all(sql, `${LAST} SELECT ${KIND} AS kind, COUNT(*) AS files, COALESCE(SUM(size), 0) AS bytes FROM last WHERE sha IS NOT NULL GROUP BY kind`)) k[r.kind as keyof typeof k] = { bytes: r.bytes, files: r.files };
  const ty = { documents: zero(), pictures: zero(), files: zero(), tables: zero(), internal: zero(), trash: zero() };
  for (const r of all(sql, `${LAST} SELECT ${TYPE} AS type, COUNT(*) AS files, COALESCE(SUM(size), 0) AS bytes FROM last WHERE sha IS NOT NULL GROUP BY type`)) ty[r.type as keyof typeof ty] = { bytes: r.bytes, files: r.files };
  const largest = all(sql, `${LAST} SELECT path, size FROM last WHERE sha IS NOT NULL ORDER BY size DESC LIMIT ${LARGEST}`);
  const hist = all(sql, `${OLD} SELECT old.path AS path, COUNT(*) AS versions, SUM(old.size) AS bytes, COALESCE((SELECT last.sha IS NULL FROM last WHERE last.path = old.path), 1) AS deleted
      FROM old GROUP BY old.path ORDER BY bytes DESC LIMIT ${LARGEST}`);
  const h = one(sql, `${OLD} SELECT COALESCE(SUM(size), 0) AS bytes, (SELECT COUNT(DISTINCT path) FROM old) AS files FROM (SELECT sha, MAX(size) AS size FROM old GROUP BY sha)`);
  const g = one(sql, `${OLD} SELECT COALESCE(SUM(size), 0) AS bytes, (SELECT COUNT(DISTINCT path) FROM old WHERE path IN (SELECT path FROM last WHERE sha IS NULL)) AS files
      FROM (SELECT sha, MAX(size) AS size FROM old WHERE path IN (SELECT path FROM last WHERE sha IS NULL) GROUP BY sha)`);
  const hi = one(sql, `${OLD} SELECT COALESCE(SUM(size), 0) AS bytes, (SELECT COUNT(DISTINCT path) FROM old WHERE ${INTERNAL}) AS files FROM (SELECT sha, MAX(size) AS size FROM old WHERE ${INTERNAL} GROUP BY sha)`);
  const d = one(sql, `${LAST} SELECT COUNT(*) AS groups, COALESCE(SUM(n), 0) AS files, COALESCE(SUM(size * (n - 1)), 0) AS bytes
      FROM (SELECT sha, COUNT(*) AS n, MAX(size) AS size FROM last WHERE sha IS NOT NULL AND ${USER_PATH} AND size > 0 GROUP BY sha HAVING COUNT(*) > 1)`);
  const freed = (i: number) => (cuts[i] ? age(sql, cuts[i].b, cuts[i].r) : 0);
  const current = Object.values(k).reduce((a, b) => ({ bytes: a.bytes + b.bytes, files: a.files + b.files }), zero());
  return {
    current, kinds: k,
    history: { bytes: h.bytes ?? 0, files: h.files ?? 0 },
    largest: largest.map((r) => ({ path: r.path, size: r.size })),
    largest_history: hist.map((r) => ({ path: r.path, bytes: r.bytes, versions: r.versions, deleted: !!r.deleted })),
    types: ty, history_deleted: { bytes: g.bytes ?? 0, files: g.files ?? 0 }, history_internal: { bytes: hi.bytes ?? 0, files: hi.files ?? 0 },
    history_age: { d7: freed(0), d30: freed(1), d90: freed(2) },
    duplicates: { groups: d.groups ?? 0, files: d.files ?? 0, bytes: d.bytes ?? 0 },
  };
}

export function none(): Omit<LibrarySpace, "id" | "name" | "deleted"> {
  const zero = (): Amount => ({ bytes: 0, files: 0 });
  return {
    current: zero(), kinds: { documents: zero(), attachments: zero(), trash: zero(), other: zero() }, history: zero(), largest: [], largest_history: [],
    types: { documents: zero(), pictures: zero(), files: zero(), tables: zero(), internal: zero(), trash: zero() }, history_deleted: zero(), history_internal: zero(),
    history_age: { d7: 0, d30: 0, d90: 0 }, duplicates: { groups: 0, files: 0, bytes: 0 },
  };
}

const VIEWS: SpaceView[] = ["files", "history", "duplicates"];
const TYPES: SpaceType[] = ["all", "documents", "pictures", "files", "tables"];
const SORTS: SpaceSort[] = ["size", "name", "time", "versions"];

export function files(sql: SqlStorage, q: Record<string, string | null>): SpaceFiles {
  const pick = <T extends string>(v: string | null, all: T[]): T => (all.includes(v as T) ? (v as T) : all[0]);
  const view = pick(q.view, VIEWS), type = pick(q.type, TYPES), sort = pick(q.sort, SORTS);
  const offset = Math.max(0, Math.floor(Number(q.offset) || 0)), limit = Math.min(200, Math.max(1, Math.floor(Number(q.limit) || 50)));
  const typed = type === "all" ? "" : `AND (${TYPE}) = '${type}'`;
  const base = `${LAST}, cur AS (SELECT sha FROM last WHERE sha IS NOT NULL),
    olds AS (SELECT path, COUNT(DISTINCT sha) AS versions, SUM(size) AS bytes FROM (SELECT DISTINCT path, sha, size FROM file_versions WHERE sha IS NOT NULL AND sha NOT IN (SELECT sha FROM cur)) GROUP BY path),
    lastgood AS (SELECT f.path, f.size, f.sha FROM file_versions f JOIN (SELECT path, MAX(seq) AS seq FROM file_versions WHERE sha IS NOT NULL GROUP BY path) m ON m.path = f.path AND m.seq = f.seq),
    copies AS (SELECT sha, COUNT(*) AS n FROM last WHERE sha IS NOT NULL AND ${USER_PATH} GROUP BY sha),
    rows AS (SELECT last.path AS path, CASE WHEN last.sha IS NULL THEN COALESCE(lastgood.size, 0) ELSE last.size END AS size, COALESCE(last.sha, lastgood.sha) AS sha,
      (SELECT time FROM file_versions WHERE path = last.path AND seq = last.seq) AS time,
      COALESCE(olds.versions, 0) AS versions, COALESCE(olds.bytes, 0) AS history_bytes, last.sha IS NULL AS deleted, COALESCE(copies.n, 0) AS copies
      FROM last LEFT JOIN olds ON olds.path = last.path LEFT JOIN lastgood ON lastgood.path = last.path LEFT JOIN copies ON copies.sha = last.sha WHERE ${USER_PATH.replace("path", "last.path")})`;
  const where = view === "files" ? "NOT deleted" : view === "history" ? "history_bytes > 0" : "NOT deleted AND copies > 1 AND size > 0";
  const order = view === "duplicates"
    ? "size * copies DESC, sha, path"
    : { size: view === "history" ? "history_bytes DESC, path" : "size DESC, path", name: "path COLLATE NOCASE", time: "time DESC, path", versions: "versions DESC, history_bytes DESC, path" }[sort];
  const total = (one(sql, `${base} SELECT COUNT(*) AS n FROM rows WHERE (${where}) ${typed}`).n as number) ?? 0;
  const items = all(sql, `${base} SELECT * FROM rows WHERE (${where}) ${typed} ORDER BY ${order} LIMIT ? OFFSET ?`, limit, offset);
  return {
    total,
    items: items.map((r) => ({ path: r.path, size: r.size ?? 0, sha: r.sha ?? null, time: r.time ?? 0, versions: r.versions ?? 0, history_bytes: r.history_bytes ?? 0, deleted: !!r.deleted, copies: r.copies ?? 0, group: view === "duplicates" ? r.sha : null })),
  };
}

export function clearFiles(sql: SqlStorage, b: { paths: string[]; deleted: boolean; internal: boolean }): { path: string; sha: string }[] {
  const conds: { sql: string; args: unknown[] }[] = [];
  for (let i = 0; i < b.paths.length; i += 90) { const part = b.paths.slice(i, i + 90); conds.push({ sql: `f.path IN (${part.map(() => "?").join(",")})`, args: part }); }
  if (b.deleted) conds.push({ sql: "f.path IN (SELECT path FROM (SELECT path, sha, MAX(seq) FROM file_versions GROUP BY path) WHERE sha IS NULL)", args: [] });
  if (b.internal) conds.push({ sql: INTERNAL.replaceAll("path", "f.path"), args: [] });
  const forget: { path: string; sha: string }[] = [];
  for (const c of conds) forget.push(...all(sql, `SELECT DISTINCT f.path, f.sha FROM file_versions f WHERE f.sha IS NOT NULL AND ${SUPERSEDED} AND ${c.sql}`, ...c.args));
  for (const c of conds) sql.exec(`DELETE FROM file_versions AS f WHERE ${SUPERSEDED} AND ${c.sql}`, ...c.args);
  return forget;
}

export function cleared(sql: SqlStorage, last: number, kept: number) {
  sql.exec("DELETE FROM file_versions AS f WHERE f.seq <= ?1 AND (f.sha IS NULL OR EXISTS (SELECT 1 FROM file_versions g WHERE g.path = f.path AND g.seq > f.seq AND g.seq <= ?2))", last, kept);
  sql.exec("DELETE FROM file_versions AS f WHERE f.sha IS NULL AND NOT EXISTS (SELECT 1 FROM file_versions g WHERE g.path = f.path AND g.seq < f.seq AND g.sha IS NOT NULL)");
}

export function dropSeqs(sql: SqlStorage, seqs: number[]) {
  if (seqs.length) sql.exec("DELETE FROM file_versions WHERE seq IN (SELECT value FROM json_each(?))", JSON.stringify(seqs));
}

export function expire(sql: SqlStorage, paths: { path: string; seq: number }[]) {
  for (const p of paths) sql.exec("DELETE FROM file_versions WHERE path = ? AND seq <= ?", p.path, p.seq);
}
